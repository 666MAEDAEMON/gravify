use crate::{
    file::{File, Lexicon},
    math::{Matrix, Norm, Quant, Row},
    vocab::Vocab,
    Result, INVALID,
};
use std::{
    fs,
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

struct Feed {
    up: Matrix,
    down: Matrix,
    norm: Norm,
}
impl Feed {
    fn load(f: &File, p: &str, d: usize) -> Result<Self> {
        let u = format!("{p}_ffn_W1");
        let m = *f.get(&u)?.shape.get(1).ok_or(INVALID)?;
        if m == 0 || m > 4096 {
            return Err(INVALID);
        }
        Ok(Self {
            up: Matrix::load(f, &u, &format!("{p}_ffn_b1"), d, m, false)?,
            down: Matrix::load(f, &format!("{p}_ffn_W2"), &format!("{p}_ffn_b2"), m, d, false)?,
            norm: Norm::load(f, &format!("{p}_ffn_ffn"), d)?,
        })
    }
    fn run(&self, x: Row) -> Row {
        let mut y = self.up.apply(&x);
        for v in &mut y {
            *v = v.max(0.);
        }
        self.norm.residual(self.down.apply(&y), &x)
    }
}
struct Attention {
    q: Matrix,
    k: Matrix,
    v: Matrix,
    o: Matrix,
    norm: Norm,
}
type Memory = Vec<(Row, Row)>;
impl Attention {
    fn load(f: &File, p: &str, d: usize) -> Result<Self> {
        let proj = |s| Matrix::load(f, &format!("{p}_W{s}"), &format!("{p}_b{s}"), d, d, false);
        Ok(Self {
            q: proj("q")?,
            k: proj("k")?,
            v: proj("v")?,
            o: proj("o")?,
            norm: Norm::load(f, &format!("{p}_Wo"), d)?,
        })
    }
    fn memory(&self, x: &[Row]) -> Memory {
        x.iter().map(|r| (self.k.apply(r), self.v.apply(r))).collect()
    }
    fn run(&self, x: Row, mem: &Memory) -> Row {
        let q = self.q.apply(&x);
        let mut out = vec![0.; q.len()];
        let size = q.len() / 8;
        let scale = (size as f32).sqrt().recip();
        let mut scores = vec![0.; mem.len()];
        for (head, dst) in out.chunks_exact_mut(size).enumerate() {
            let i = head * size;
            let query = &q[i..i + size];
            let mut high = f32::NEG_INFINITY;
            for (s, (k, _)) in scores.iter_mut().zip(mem) {
                *s = query.iter().zip(&k[i..i + size]).map(|(a, b)| a * b).sum::<f32>() * scale;
                high = high.max(*s);
            }
            let mut sum = 0.;
            for s in &mut scores {
                *s = (*s - high).exp();
                sum += *s;
            }
            for (s, (_, v)) in scores.iter().zip(mem) {
                let weight = s / sum;
                for (a, b) in dst.iter_mut().zip(&v[i..i + size]) {
                    *a += weight * b;
                }
            }
        }
        self.norm.residual(self.o.apply(&out), &x)
    }
}
struct Decoder {
    gate: Matrix,
    update: Matrix,
    norm: Norm,
    context: Attention,
    feed: Feed,
}
impl Decoder {
    fn step(&self, x: Row, cell: &mut [f32], mem: &Memory) -> Row {
        let gate = self.gate.apply(&x);
        let mut y = self.update.apply(&x);
        for ((s, v), g) in cell.iter_mut().zip(&mut y).zip(gate) {
            let keep = 1. / (1. + (-g).exp());
            *s = keep * *s + (1. - keep) * *v;
            *v = s.max(0.);
        }
        self.feed.run(self.context.run(self.norm.residual(y, &x), mem))
    }
}

pub struct Model {
    src: Arc<Vocab>,
    dst: Arc<Vocab>,
    input: Arc<Matrix>,
    output: Arc<Matrix>,
    bias: Row,
    lex: Lexicon,
    enc: Vec<(Attention, Feed)>,
    dec: Vec<Decoder>,
    d: usize,
}
impl Model {
    pub fn load(dir: &Path) -> Result<Self> {
        let read = |path: &str, max| -> Result<Vec<u8>> {
            let file = fs::File::open(dir.join(path)).map_err(|_| "Translation model unavailable")?;
            use std::io::Read;
            let len = file.metadata().map_err(|_| INVALID)?.len();
            if len > max {
                return Err(INVALID);
            }
            let mut buf = Vec::with_capacity(len as usize + 1);
            file.take(max + 1).read_to_end(&mut buf).map_err(|_| INVALID)?;
            if buf.len() as u64 > max {
                return Err(INVALID);
            }
            Ok(buf)
        };
        let raw = read("model", 70_000_000)?;
        let file = File::parse(&raw)?;
        let f = &file;
        let cfg = std::str::from_utf8(f.get("special:model.yml")?.raw).map_err(|_| INVALID)?;
        let option =
            |key: &str| cfg.lines().find_map(|l| l.split_once(": ").filter(|(k, _)| *k == key).map(|(_, v)| v));
        let number = |key| option(key).and_then(|s| s.parse::<usize>().ok()).ok_or(INVALID);
        let d = number("dim-emb")?;
        if !matches!(d, 256 | 384 | 512)
            || number("transformer-heads")? != 8
            || number("enc-depth")? > 12
            || number("dec-depth")? > 8
            || option("transformer-postprocess") != Some("dan")
            || option("dec-cell") != Some("ssru")
            || option("transformer-ffn-activation") != Some("relu")
        {
            return Err(INVALID);
        }
        let vocab = |name| Vocab::parse(&read(name, 4_000_000)?).map(Arc::new);
        let embedding = |name, n| Matrix::load(f, name, "", n, d, true).map(Arc::new);
        let (src, dst, input, output) = if f.get("Wemb").is_ok() {
            let v = vocab("vocab")?;
            let w = embedding("Wemb", v.len())?;
            (v.clone(), v, w.clone(), w)
        } else {
            let a = vocab("srcVocab")?;
            let b = vocab("trgVocab")?;
            let input = embedding("encoder_Wemb", a.len())?;
            let output = embedding("decoder_Wemb", b.len())?;
            (a, b, input, output)
        };
        let bias = f.vector("decoder_ff_logit_out_b", dst.len())?;
        let mut enc = Vec::new();
        for i in 1..=number("enc-depth")? {
            let p = format!("encoder_l{i}");
            enc.push((Attention::load(f, &format!("{p}_self"), d)?, Feed::load(f, &p, d)?));
        }
        let mut dec = Vec::new();
        for i in 1..=number("dec-depth")? {
            let p = format!("decoder_l{i}");
            dec.push(Decoder {
                gate: Matrix::load(f, &format!("{p}_rnn_Wf"), &format!("{p}_rnn_bf"), d, d, false)?,
                update: Matrix::load(f, &format!("{p}_rnn_W"), "", d, d, false)?,
                norm: Norm::load(f, &format!("{p}_rnn_ffn"), d)?,
                context: Attention::load(f, &format!("{p}_context"), d)?,
                feed: Feed::load(f, &p, d)?,
            });
        }
        drop(raw);
        let lex = Lexicon::parse(&read("lexicalShortlist", 32_000_000)?, src.len(), dst.len())?;
        Ok(Self { src, dst, input, output, bias, lex, enc, dec, d })
    }

    pub fn translate(&self, text: &str) -> Result<String> {
        if text.len() > 4096 {
            return Err("Line too long");
        }
        let ids = self.src.encode(text);
        if ids.len() > 128 {
            return Err("Line too long");
        }
        let mut rows = ids.iter().enumerate().map(|(i, &id)| position(self.input.embedding(id), i)).collect::<Vec<_>>();
        for (att, ff) in &self.enc {
            let mem = att.memory(&rows);
            rows = rows.into_iter().map(|x| ff.run(att.run(x, &mem))).collect();
        }
        let memory = self.dec.iter().map(|layer| layer.context.memory(&rows)).collect::<Vec<_>>();
        let mut cells = vec![vec![0.; self.d]; self.dec.len()];
        let candidates = self.lex.candidates(&ids);
        let mut words = Vec::new();
        for i in 0..(ids.len() * 3 + 6).min(160) {
            let mut x = position(words.last().map_or_else(|| vec![0.; self.d], |&id| self.output.embedding(id)), i);
            for ((layer, cell), mem) in self.dec.iter().zip(&mut cells).zip(&memory) {
                x = layer.step(x, cell, mem);
            }
            let q = Quant::new(&x);
            let mut high = f32::NEG_INFINITY;
            let mut best = 0;
            for &id in &candidates {
                let score = self.output.score(&q, id) + self.bias[id];
                if score > high {
                    high = score;
                    best = id;
                }
            }
            if best == 0 {
                break;
            }
            words.push(best);
        }
        Ok(self.dst.decode(&words))
    }

    /// One caller owns the batch. Results may finish out of order.
    pub fn batch(&self, lines: &[String], emit: impl Fn(usize, Result<String>) + Sync, stop: impl Fn() -> bool + Sync) {
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..lines.len().min(4) {
                scope.spawn(|| {
                    crate::low_priority();
                    while !stop() {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(line) = lines.get(i) else { break };
                        emit(i, self.translate(line));
                    }
                });
            }
        });
    }
}

fn position(mut row: Row, index: usize) -> Row {
    let half = row.len() / 2;
    for i in 0..half {
        let angle = index as f32 * 1e-4_f32.powf(i as f32 / (half - 1) as f32);
        let (s, c) = angle.sin_cos();
        row[i] += s;
        row[i + half] += c;
    }
    row
}

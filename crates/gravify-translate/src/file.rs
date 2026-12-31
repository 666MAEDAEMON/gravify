//! Version-one Marian binary and Bergamot's binary lexical shortlist.
//! Dimensions are logical input × output. Quantized projections are stored by output.
use crate::{Result, INVALID};
use std::collections::HashMap;

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n).ok_or(INVALID)?;
        self.0 = b;
        Ok(a)
    }
    fn word(&mut self) -> Result<usize> {
        u64::from_le_bytes(self.take(8)?.try_into().unwrap()).try_into().map_err(|_| INVALID)
    }
}

pub struct Tensor<'a> {
    pub raw: &'a [u8],
    pub shape: Vec<usize>,
    pub kind: usize,
}

pub struct File<'a>(HashMap<String, Tensor<'a>>);
impl<'a> File<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        let mut r = Reader(data);
        if r.word()? != 1 {
            return Err(INVALID);
        }
        let count = r.word()?;
        if count == 0 || count > 1024 {
            return Err(INVALID);
        }
        let mut headers = Vec::new();
        for _ in 0..count {
            let (n, kind, rank, size) = (r.word()?, r.word()?, r.word()?, r.word()?);
            if n > 256 || !(1..=4).contains(&rank) {
                return Err(INVALID);
            }
            headers.push((n, kind, rank, size));
        }
        let mut names = Vec::new();
        for &(n, ..) in &headers {
            names.push(
                std::str::from_utf8(r.take(n)?.strip_suffix(&[0]).ok_or(INVALID)?).map_err(|_| INVALID)?.to_owned(),
            );
        }
        let mut shapes = Vec::new();
        for &(_, _, rank, _) in &headers {
            let mut shape = Vec::new();
            for _ in 0..rank {
                shape.push(u32::from_le_bytes(r.take(4)?.try_into().unwrap()) as usize);
            }
            shapes.push(shape);
        }
        let pad = r.word()?;
        r.take(pad)?;
        let mut tensors = HashMap::new();
        for ((name, shape), (_, kind, _, size)) in names.into_iter().zip(shapes).zip(headers) {
            if tensors.insert(name, Tensor { raw: r.take(size)?, shape, kind }).is_some() {
                return Err(INVALID);
            }
        }
        Ok(Self(tensors))
    }
    pub fn get(&self, key: &str) -> Result<&Tensor<'a>> {
        self.0.get(key).ok_or(INVALID)
    }
    pub fn vector(&self, key: &str, n: usize) -> Result<Vec<f32>> {
        let t = self.get(key)?;
        if t.kind != 1028 || !(t.shape == [n] || t.shape == [1, n]) || t.raw.len() < 4 * n {
            return Err(INVALID);
        }
        t.raw[..4 * n]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| {
                let x = f32::from_le_bytes(*b);
                x.is_finite().then_some(x).ok_or(INVALID)
            })
            .collect()
    }
}

pub struct Lexicon {
    first: usize,
    spans: Vec<usize>,
    words: Vec<u32>,
    target: usize,
}
impl Lexicon {
    pub fn parse(raw: &[u8], source: usize, target: usize) -> Result<Self> {
        let mut r = Reader(raw);
        if r.take(8)? != 0xf11a48d5013417f5u64.to_le_bytes() {
            return Err(INVALID);
        }
        r.take(8)?;
        let first = r.word()?;
        let _per_word = r.word()?;
        let n = r.word()?;
        let total = r.word()?;
        if first == 0 || first > target || n != source + 1 || total > 8_000_000 {
            return Err(INVALID);
        }
        let spans =
            r.take(n * 8)?.as_chunks::<8>().0.iter().map(|b| u64::from_le_bytes(*b) as usize).collect::<Vec<_>>();
        if spans[0] != 0 || spans[n - 1] != total || !spans.is_sorted() {
            return Err(INVALID);
        }
        let words = r.take(total * 4)?.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect::<Vec<_>>();
        if words.iter().any(|&w| w as usize >= target) {
            return Err(INVALID);
        }
        Ok(Self { first, spans, words, target })
    }
    pub fn candidates(&self, input: &[usize]) -> Vec<usize> {
        let mut list = (0..self.first).collect::<Vec<_>>();
        for &i in input {
            if i < self.target {
                list.push(i);
            }
            list.extend(self.words[self.spans[i]..self.spans[i + 1]].iter().map(|&n| n as usize));
        }
        list.sort_unstable();
        list.dedup();
        list
    }
}

#[test]
fn reads_an_invented_scalar_and_rejects_truncation() {
    let mut b = Vec::new();
    for n in [1u64, 1, 2, 1028, 1, 4] {
        b.extend(n.to_le_bytes());
    }
    b.extend(b"x\0");
    b.extend(1u32.to_le_bytes());
    b.extend(0u64.to_le_bytes());
    b.extend(2.5f32.to_le_bytes());
    for i in 0..b.len() {
        assert!(File::parse(&b[..i]).is_err());
    }
    assert_eq!(File::parse(&b).unwrap().vector("x", 1).unwrap(), [2.5]);
}

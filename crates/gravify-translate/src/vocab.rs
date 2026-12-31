//! SentencePiece model format, unigram Viterbi segmentation and BPE. See
//! google/sentencepiece src/sentencepiece_model.proto. No C++ runtime.
use crate::{Result, INVALID};
use prost::Message;
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

#[derive(Message)]
struct SentencePiece {
    #[prost(message, repeated, tag = "1")]
    pieces: Vec<Piece>,
    #[prost(message, optional, tag = "2")]
    trainer: Option<Trainer>,
}
#[derive(Message)]
struct Trainer {
    #[prost(int32, optional, tag = "3")]
    kind: Option<i32>,
}
#[derive(Message)]
struct Piece {
    #[prost(string, tag = "1")]
    word: String,
    #[prost(float, tag = "2")]
    score: f32,
    #[prost(int32, optional, tag = "3")]
    kind: Option<i32>,
}
pub struct Vocab {
    pieces: Vec<Piece>,
    ids: HashMap<String, usize>,
    bytes: [usize; 256],
    max: usize,
    bpe: bool,
}
impl Vocab {
    pub fn parse(raw: &[u8]) -> Result<Self> {
        let model = SentencePiece::decode(raw).map_err(|_| INVALID)?;
        let kind = model.trainer.and_then(|t| t.kind).unwrap_or(1);
        let pieces = model.pieces;
        if pieces.len() < 3
            || pieces.len() > 128000
            || pieces[0].word != "</s>"
            || pieces[1].word != "<unk>"
            || !matches!(kind, 1 | 2)
        {
            return Err(INVALID);
        }
        let mut ids = HashMap::new();
        let mut bytes = [1; 256];
        let mut max = 0;
        for (i, p) in pieces.iter().enumerate() {
            if p.word.is_empty() || !p.score.is_finite() {
                return Err(INVALID);
            }
            match p.kind.unwrap_or(1) {
                1 => {
                    max = max.max(p.word.len());
                    ids.insert(p.word.clone(), i);
                }
                6 => {
                    let code = p.word.strip_prefix("<0x").and_then(|s| s.strip_suffix('>')).ok_or(INVALID)?;
                    if code.len() != 2 {
                        return Err(INVALID);
                    }
                    bytes[u8::from_str_radix(code, 16).map_err(|_| INVALID)? as usize] = i;
                }
                _ => {}
            }
        }
        Ok(Self { pieces, ids, bytes, max, bpe: kind == 2 })
    }
    pub fn len(&self) -> usize {
        self.pieces.len()
    }
    pub fn encode(&self, text: &str) -> Vec<usize> {
        let mut s = String::new();
        for word in text.nfkc().collect::<String>().split_whitespace() {
            s.push('▁');
            s.push_str(word);
        }
        let chunks = if self.bpe { self.merge(&s) } else { self.segment(&s) };
        let mut ids = Vec::new();
        for chunk in chunks {
            if let Some(&id) = self.ids.get(chunk) {
                ids.push(id);
            } else {
                ids.extend(chunk.bytes().map(|b| self.bytes[b as usize]));
            }
        }
        ids.push(0);
        ids
    }
    fn segment<'a>(&self, s: &'a str) -> Vec<&'a str> {
        let mut path = vec![(f32::NEG_INFINITY, 0); s.len() + 1];
        path[0].0 = 0.;
        for (i, ch) in s.char_indices() {
            let score = path[i].0;
            let end = i + ch.len_utf8();
            if score - 100. > path[end].0 {
                path[end] = (score - 100., i);
            }
            for j in end..=s.len().min(i + self.max) {
                if !s.is_char_boundary(j) {
                    continue;
                }
                if let Some(&id) = self.ids.get(&s[i..j]) {
                    let prob = score + self.pieces[id].score;
                    if prob > path[j].0 {
                        path[j] = (prob, i);
                    }
                }
            }
        }
        let mut chunks = Vec::new();
        let mut pos = s.len();
        while pos > 0 {
            let prev = path[pos].1;
            chunks.push(&s[prev..pos]);
            pos = prev;
        }
        chunks.reverse();
        chunks
    }
    fn merge<'a>(&self, s: &'a str) -> Vec<&'a str> {
        let mut cuts = s.char_indices().map(|(i, _)| i).chain([s.len()]).collect::<Vec<_>>();
        loop {
            let mut best = None;
            let mut high = f32::NEG_INFINITY;
            for (i, w) in cuts.windows(3).enumerate() {
                if let Some(&id) = self.ids.get(&s[w[0]..w[2]]) {
                    if self.pieces[id].score > high {
                        best = Some(i + 1);
                        high = self.pieces[id].score;
                    }
                }
            }
            let Some(i) = best else { break };
            cuts.remove(i);
        }
        cuts.windows(2).map(|w| &s[w[0]..w[1]]).collect()
    }
    pub fn decode(&self, ids: &[usize]) -> String {
        let mut text = Vec::new();
        for &id in ids {
            let piece = &self.pieces[id];
            match piece.kind.unwrap_or(1) {
                6 => text.push(u8::from_str_radix(&piece.word[3..5], 16).unwrap()),
                1 | 4 => text.extend_from_slice(piece.word.as_bytes()),
                _ => {}
            }
        }
        String::from_utf8_lossy(&text).replace('▁', " ").trim().to_owned()
    }
}
#[test]
fn invented_sentencepiece_handles_spaces_and_chooses_the_best_path() {
    let pieces = ["</s>", "<unk>", "▁", "a", "b", "▁ab"]
        .iter()
        .map(|w| Piece { word: w.to_string(), score: -1., kind: None })
        .collect();
    let bytes = SentencePiece { pieces, trainer: None }.encode_to_vec();
    let v = Vocab::parse(&bytes).unwrap();
    assert_eq!(v.encode(" ab  a "), [5, 2, 3, 0]);
    assert_eq!(v.decode(&[5, 2, 3]), "ab a");
    assert!(Vocab::parse(&bytes[..3]).is_err());
}

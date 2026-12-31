//! Shape an unbroken Latin label as a single run, including kerning
//! across spaces. Keep fallback, bidi and wrapping in cosmic-text.

use super::*;
use harfrust::{Feature, FontRef, ShaperData, ShaperInstance, Tag, UnicodeBuffer, Variation};
use unicode_segmentation::UnicodeSegmentation;

impl TextEngine {
    pub(super) fn label_run(
        &mut self,
        text: &str,
        style: &TextStyle,
        face: FaceMetrics,
        height: f32,
        baseline: f32,
    ) -> Option<TextLayout> {
        if text.is_empty()
            || !text
                .chars()
                .all(|c| matches!(c, ' '..='~' | '\u{00a0}'..='\u{024f}' | '\u{2010}'..='\u{2027}'))
        {
            return None;
        }
        let weight = CtWeight(face.weight);
        let font = self.fonts.get_font(face.id, weight)?;
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let mut features = Vec::new();
        if style.tabular {
            features.push(Feature::new(Tag::new(b"tnum"), 1, ..));
        }
        if style.letter_spacing != 0. {
            features.push(Feature::new(Tag::new(b"liga"), 0, ..));
            features.push(Feature::new(Tag::new(b"clig"), 0, ..));
        }
        let shaped = if face.width_axis {
            // CSS font-stretch: normal resolves to 100 even when the default
            // coordinate in the file is different. Use the same axes for ink.
            let data = FontRef::from_index(font.data(), self.fonts.db().face(face.id)?.index).ok()?;
            let axes = ShaperInstance::from_variations(
                &data,
                [
                    Variation { tag: Tag::new(b"wdth"), value: 100. },
                    Variation { tag: Tag::new(b"wght"), value: face.weight as f32 },
                ],
            );
            let shaper = ShaperData::new(&data);
            shaper.shaper(&data).instance(Some(&axes)).build().shape(buffer, &features)
        } else {
            font.shaper().shape(buffer, &features)
        };
        let unit = style.size / font.metrics().units_per_em as f32;
        let mut glyphs = Vec::with_capacity(shaped.len());
        let mut cells = Vec::with_capacity(shaped.len());
        let mut x = 0.;
        let infos = shaped.glyph_infos();
        for (i, (g, p)) in infos.iter().zip(shaped.glyph_positions()).enumerate() {
            // A missing character or a multi-glyph cluster needs the general path.
            let start = g.cluster as usize;
            let end = infos.get(i + 1).map_or(text.len(), |n| n.cluster as usize);
            if g.glyph_id == 0 || start >= end {
                return None;
            }
            glyphs.push(Glyph {
                start,
                pos: vec2(x + p.x_offset as f32 * unit, baseline - p.y_offset as f32 * unit),
                font: face.id,
                glyph: g.glyph_id as u16,
                weight,
                flags: CacheKeyFlags::empty(),
                width_axis: face.width_axis,
            });
            let advance = p.x_advance as f32 * unit + style.letter_spacing * style.size;
            // A ligature paints once but each grapheme still has a caret position.
            if end == start + 1 {
                cells.push(Cell { start, end, left: x, right: x + advance, rtl: false });
            } else {
                let cluster = &text[start..end];
                let step = advance / cluster.graphemes(true).count() as f32;
                for (j, (at, part)) in cluster.grapheme_indices(true).enumerate() {
                    let left = x + step * j as f32;
                    cells.push(Cell {
                        start: start + at,
                        end: start + at + part.len(),
                        left,
                        right: left + step,
                        rtl: false,
                    });
                }
            }
            x += advance;
        }
        Some(TextLayout {
            size: vec2(x, height),
            font_size: style.size,
            baseline,
            glyphs,
            lines: vec![Line { top: 0., height, start: 0, end: text.len(), cells, rtl: false }],
            #[cfg(feature = "marks")]
            text: text.into(),
            #[cfg(feature = "marks")]
            cut: false,
        })
    }

    pub(super) fn variable_image(&mut self, key: CacheKey) -> Option<cosmic_text::SwashImage> {
        use swash::scale::{Render, Source};
        let font = self.fonts.get_font(key.font_id, key.font_weight)?;
        let mut scaler = self
            .variable_scaler
            .builder(font.as_swash())
            .size(f32::from_bits(key.font_size_bits))
            .variations([("wdth", 100.), ("wght", key.font_weight.0 as f32)])
            .hint(true)
            .build();
        Render::new(&[Source::Outline])
            .offset(swash::zeno::Vector::new(key.x_bin.as_float(), key.y_bin.as_float()))
            .render(&mut scaler, key.glyph_id)
    }
}

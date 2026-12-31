//! Decode the bundled Windows icon previews once, outside the frame loop, and pack the licenses of others and the texts of
//! each language.
use std::{collections::HashMap, env, fs, io::Write, path::Path, path::PathBuf};

#[path = "src/words/turkish.rs"]
mod turkish;

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (name, path) in
        [("gravify", "../../assets/icon/gravify.ico"), ("spotify", "../../assets/icon/spotify/spotify.ico")]
    {
        println!("cargo:rerun-if-changed={path}");
        let ico = fs::read(path).unwrap();
        let count = u16::from_le_bytes([ico[4], ico[5]]);
        let entry =
            ico[6..].as_chunks::<16>().0.iter().take(count.into()).find(|e| e[..2] == [96, 96]).expect("96px icon");
        let offset = u32::from_le_bytes(entry[12..].try_into().unwrap()) as usize;
        let mut png = png::Decoder::new(&ico[offset..]).read_info().unwrap();
        let mut rgba = vec![0; png.output_buffer_size()];
        let image = png.next_frame(&mut rgba).unwrap();
        assert_eq!(
            (image.width, image.height, image.color_type, image.buffer_size()),
            (96, 96, png::ColorType::Rgba, 96 * 96 * 4)
        );
        fs::write(out.join(format!("{name}.rgba")), rgba).unwrap();
    }
    // Made by `gravify-release licenses`.
    let path = "../../THIRD_PARTY.md";
    println!("cargo:rerun-if-changed={path}");
    let text = fs::read_to_string(path).unwrap().replace('\r', "");
    fs::write(out.join("third_party.br"), packed(&text, 9)).unwrap();
    words(&out);
}

fn packed(text: &str, quality: u32) -> Vec<u8> {
    let mut packed = brotli::CompressorWriter::new(Vec::new(), 1 << 16, quality, 22);
    packed.write_all(text.as_bytes()).unwrap();
    packed.into_inner()
}

/// `src/words/<code>.tsv`, each as the translations alone in the order of the Turkish table. One that is missing is empty.
fn words(out: &Path) {
    println!("cargo:rerun-if-changed=src/words");
    let mut files: Vec<_> = fs::read_dir("src/words").unwrap().map(|f| f.unwrap().path()).collect();
    files.retain(|f| f.extension().is_some_and(|e| e == "tsv"));
    files.sort();
    let mut code = "fn packed(code: &str) -> &'static [u8] {\n    match code {\n".to_owned();
    for file in files {
        println!("cargo:rerun-if-changed={}", file.display());
        let text = fs::read_to_string(&file).unwrap();
        let rows: HashMap<_, _> = text.lines().filter_map(|line| line.split_once('\t')).collect();
        let row = |(english, _): &(&str, &str)| *rows.get(&*english.replace('\n', "\\n")).unwrap_or(&"");
        let all: Vec<_> = turkish::WORDS.iter().map(row).collect();
        let name = file.file_stem().unwrap().to_str().unwrap();
        fs::write(out.join(format!("{name}.br")), packed(&all.join("\0").replace("\\n", "\n"), 11)).unwrap();
        code += &format!("        {name:?} => include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{name}.br\")),\n");
    }
    fs::write(out.join("words.rs"), code + "        _ => &[],\n    }\n}\n").unwrap();
}

use gravify_api::parsers::parse_lyrics;
use serde_json::json;

#[test]
fn alternatives_are_indexed_by_the_original_lines() {
    let value = json!({"lyrics":{"lines":[{"words":"A blue box"},{"words":""},{"words":"Another box"}],
        "alternatives":[{"language":"tr","lines":["Mavi kutu",null,"Başka kutu"]},
            {"language":"de","lines":["Short"]},{"language":"es","lines":true}]}});
    let text = parse_lyrics(&value).unwrap();
    assert_eq!(text.alternatives.len(), 1);
    let alt = &text.alternatives[0];
    assert_eq!(&*alt.language, "tr");
    assert_eq!(&*alt.lines[1], "");
    assert_eq!(&*alt.lines[2], "Başka kutu");
}

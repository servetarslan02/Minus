use super::*;

#[test]
fn encodings_round_trip_and_line_numbers_are_stripped() {
    for enc in [TextEncoding::Utf16Le, TextEncoding::Windows1254, TextEncoding::Utf8] {
        let raw = enc.encode("ığüşöçİ\r\nx").unwrap();
        let (text, got) = TextEncoding::decode(&raw).unwrap();
        assert_eq!((text.as_str(), got), ("ığüşöçİ\r\nx", enc));
    }
    assert!(TextEncoding::Windows1254.encode("漢").is_none());
    assert!(TextEncoding::decode(&[1, 0, 200, 0]).is_none());
    assert_eq!(strip_line_numbers("12: let a;\n13:   b").as_deref(), Some("let a;\n  b"));
    assert!(strip_line_numbers("12: a\nfn x() {}").is_none());
}

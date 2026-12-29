//! A separate package with no dependency on the pricing rules.
pub fn shipping_label(reference: u32) -> String {
    format!("P-{reference:06}")
}

#[test]
fn label_format() {
    assert_eq!(shipping_label(72), "P-000072");
}

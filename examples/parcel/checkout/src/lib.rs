//! An order total includes postage.
pub fn total(subtotal_cents: u32, grams: u32) -> u64 {
    u64::from(subtotal_cents) + u64::from(parcel_rates::postage(grams))
}

#[test]
fn order_total() {
    assert_eq!(total(1000, 500), 1390);
}

//! All amounts are in cents. A parcel weighing exactly 500 g is in the lower band.
pub fn postage(grams: u32) -> u32 {
    if grams <= 500 { 390 } else { 650 }
}

pub fn pickup_fee(member: bool) -> u32 {
    if member { 0 } else { 120 }
}

pub fn tracking_fee(signature: bool) -> u32 {
    if signature { 200 } else { 50 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weight_boundary() {
        assert_eq!(postage(500), 390);
        assert_eq!(postage(501), 650);
    }

    #[test]
    fn member_pickup() {
        assert_eq!(pickup_fee(true), 0);
        assert_eq!(pickup_fee(false), 120);
    }

    #[test]
    fn signed_delivery() {
        assert!(tracking_fee(true) > tracking_fee(false));
    }
}

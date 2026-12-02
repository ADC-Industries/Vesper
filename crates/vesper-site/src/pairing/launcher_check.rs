//! A Vesper Launcher's pairing's check code.

/// A Vesper Launcher's pairing's check code: 6 random digits, made for each request. The
/// asking machine shows it while it waits (`PairPending.checkCode`), and the waiting list shows
/// the same with the request (`PairingRequest.checkCode`), so the person approving can see the
/// request is that machine's. Nothing but the request and its asker knows it: a request made
/// with another machine's ID gets a code of its own.
pub(super) fn check_code() -> String {
    // Uniform over 000000–999999: values past the last whole million are drawn again.
    const LIMIT: u32 = u32::MAX - u32::MAX % 1_000_000;
    loop {
        let mut b = [0u8; 4];
        getrandom::fill(&mut b).expect("the operating system's random source failed");
        let n = u32::from_le_bytes(b);
        if n < LIMIT {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_codes_are_six_random_digits() {
        let codes: std::collections::HashSet<String> = (0..50).map(|_| check_code()).collect();
        assert!(
            codes
                .iter()
                .all(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_digit()))
        );
        assert!(codes.len() > 45, "random codes repeat rarely: {codes:?}");
    }
}

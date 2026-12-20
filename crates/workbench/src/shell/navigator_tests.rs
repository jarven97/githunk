use super::parse_hex_oid;

#[test]
fn parse_hex_oid_parses_40_char_hex_and_rejects_invalid() {
    let oid = parse_hex_oid("0123456789abcdef0123456789abcdef01234567").expect("valid oid");
    assert_eq!(oid[0], 0x01);
    assert_eq!(oid[1], 0x23);
    assert_eq!(oid[7], 0xef);
    assert_eq!(oid[19], 0x67);

    assert!(parse_hex_oid("012345").is_none());
    assert!(parse_hex_oid("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz").is_none());
}

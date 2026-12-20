use super::cmp_ignore_case;
use std::cmp::Ordering;

#[test]
fn cmp_ignore_case_matches_lowercase_ordering() {
    assert_eq!(cmp_ignore_case("Alice", "alice"), Ordering::Equal);
    assert_eq!(cmp_ignore_case("alice", "Bob"), Ordering::Less);
    assert_eq!(cmp_ignore_case("Zoe", "bob"), Ordering::Greater);
    assert_eq!(cmp_ignore_case("Ärger", "ärger"), Ordering::Equal);
    assert_eq!(cmp_ignore_case("张三", "李四"), "张三".cmp("李四"));
}

use super::*;

#[test]
fn report_is_first_and_every_failed_command_stops_publication() {
    let mut step = first();
    for expected in [Report, Profile, Clean, Make, Issue] {
        assert_eq!(step, expected);
        for code in [1, 2, 71, 143] {
            assert_eq!(advance(step, code, false), Exit(code));
        }
        step = advance(step, 0, true);
    }
    assert_eq!(step, Exit(0));
}

#[test]
fn reject_an_absent_profile_or_modified_source_before_make() {
    assert_eq!(advance(Profile, 0, false), Exit(1));
    assert_eq!(advance(Clean, 0, false), Exit(1));
    assert_eq!(advance(Clean, 0, true), Make);
}

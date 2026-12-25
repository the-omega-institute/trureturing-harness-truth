use super::*;

const TREE: &[u8] = b"profile\nprojection\n";
const RAW: &[u8] = b"profile\0projection\0";
const SDK: &[u8] = b"10.0.103\n";
const KEY: &[u8] = b"c8e433d56af28d0d908a4831bf3bedf9b29ac28b\n";

fn ok(step: Step, data: &[u8]) -> Step {
    advance(step, 0, data.to_vec(), true, true, true)
}

#[test]
fn report_precedes_profile_even_when_both_fail() {
    assert_eq!(advance(first(), 2, vec![], false, true, true), Exit(2));
    let profile = advance(first(), 0, vec![], false, true, true);
    assert_eq!(profile, Profile);
    for enabled in [true, false] {
        assert_eq!(
            advance(profile.clone(), 0, vec![], false, enabled, true),
            Exit(1)
        );
    }
}

#[test]
fn disabled_skips_identity_and_receipt() {
    let make = advance(Profile, 0, vec![], true, false, true);
    assert_eq!(make, Make(None));
    assert_eq!(ok(make, &[]), Issue(false));
    assert_eq!(ok(Issue(false), b"stale"), Exit(0));
}

#[test]
fn cached_path_preserves_bytes_and_stops_at_every_failure() {
    let mut step = first();
    for (expected, data) in [
        (Report, &[][..]),
        (Profile, &[]),
        (Tree, TREE),
        (Confirm(TREE.to_vec()), RAW),
        (Status(TREE.to_vec()), &[]),
        (Sdk(TREE.to_vec()), SDK),
        (Hash([TREE, SDK].concat()), KEY),
        (Make(Some(KEY[..40].to_vec())), &[]),
        (Issue(true), &[]),
        (Receipt, b"Scribe resources reused=1 built=0\n"),
        (Export, &[]),
    ] {
        assert_eq!(step, expected);
        assert_eq!(
            advance(step.clone(), 71, data.to_vec(), true, true, true),
            Exit(71)
        );
        step = ok(step, data);
    }
    assert_eq!(step, Exit(0));
    assert_eq!(
        hash_input(TREE.to_vec(), SDK),
        b"profile\nprojection\n10.0.103\n"
    );
}

#[test]
fn missing_and_truncated_identity_do_not_reach_make() {
    for step in [
        Tree,
        Confirm(TREE.to_vec()),
        Sdk(TREE.to_vec()),
        Hash(vec![]),
    ] {
        assert_eq!(ok(step, b""), Exit(1));
    }
    assert_eq!(
        advance(
            Confirm(b"profile\n".to_vec()),
            0,
            RAW.to_vec(),
            true,
            true,
            true
        ),
        Exit(1)
    );
    assert_eq!(
        ok(Confirm(TREE.to_vec()), b"profile\0incomplete\0"),
        Exit(1)
    );
    assert_eq!(ok(Confirm(TREE.to_vec()), TREE), Exit(1));
    assert_eq!(
        ok(Status(TREE.to_vec()), b" M Golden/Projection/x.json\n"),
        Exit(1)
    );
    for data in [&b"10.0.103"[..], b"10.0\n103\n", b"\n", b"error\n"] {
        assert_eq!(ok(Sdk(TREE.to_vec()), data), Exit(1));
    }
    assert_eq!(ok(Hash(vec![]), &KEY[1..]), Exit(1));
    let mut invalid = KEY.to_vec();
    invalid[3] = b'g';
    assert_eq!(ok(Hash(vec![]), &invalid), Exit(1));
}

#[test]
fn no_export_without_a_receipt_and_destination() {
    assert_eq!(ok(Receipt, &[]), Exit(0));
    assert_eq!(
        advance(Receipt, 0, b"receipt".to_vec(), true, true, false),
        Exit(0)
    );
}

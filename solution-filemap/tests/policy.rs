use trureturing_solution_filemap::policy::{finish, same_input};

#[test]
fn solution_failure_precedes_check_failure_and_input_drift() {
    for (empty, stable, fallback) in [
        (true, true, 0),
        (true, false, 1),
        (false, true, 1),
        (false, false, 1),
    ] {
        assert_eq!(finish(0, empty, stable, 0), fallback);
        for code in 1..=u8::MAX {
            assert_eq!(finish(code, empty, stable, 0), code);
            for check in 0..=u8::MAX {
                assert_eq!(finish(check, empty, stable, code), code);
            }
        }
    }
}

#[test]
fn only_equal_32_byte_inputs_match() {
    let digest = [0xa5; 32];
    assert!(same_input(&digest, &digest));
    for i in 0..digest.len() {
        let mut changed = digest;
        changed[i] ^= 1;
        assert!(!same_input(&digest, &changed));
    }
    for length in [0, 31, 33, 64] {
        let invalid = vec![0xa5; length];
        assert!(!same_input(&invalid, &invalid));
        assert!(!same_input(&digest, &invalid));
        assert!(!same_input(&invalid, &digest));
    }
}

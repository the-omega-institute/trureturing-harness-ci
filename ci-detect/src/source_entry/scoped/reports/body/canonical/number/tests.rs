use super::render;

const OUTSIDE: &str = "JSON number is outside the exact canonical decimal domain.";

#[test]
fn canonical_fixed_and_scientific_forms() {
    for (raw, expected) in [
        ("-0", "0"),
        ("0.0001", "0.0001"),
        ("1e-5", "1e-5"),
        ("1e+27", "1000000000000000000000000000"),
        ("-1.2500e-6", "-1.25e-6"),
        ("1e-28", "1e-28"),
        (
            "1000000000000000000000000000",
            "1000000000000000000000000000",
        ),
        ("0e999999999999999999999", "0"),
    ] {
        assert_eq!(render(raw).unwrap(), expected);
    }
}

#[test]
fn decimal_extremes_and_domain_rejection() {
    assert_eq!(
        render("79228162514264337593543950335").unwrap(),
        "79228162514264337593543950335"
    );
    assert_eq!(
        render("79228162514264337593543950335.49").unwrap(),
        "79228162514264337593543950335"
    );
    assert_eq!(
        render("79228162514264337593543950335.5").unwrap_err(),
        OUTSIDE
    );
    assert_eq!(render("1e999999999999999999999").unwrap_err(), OUTSIDE);
    assert_eq!(render("1e-999999999999999999999").unwrap(), "0");
}

#[test]
fn a_carry_at_the_coefficient_limit_spends_a_scale_digit_or_fails() {
    for (raw, expected) in [
        (
            "7922816251426433759354395033.54",
            "7922816251426433759354395033.5",
        ),
        (
            "7922816251426433759354395033.55",
            "7922816251426433759354395034",
        ),
        (
            "7922816251426433759354395034.5",
            "7922816251426433759354395034",
        ),
        (
            "7922816251426433759354395034.50001",
            "7922816251426433759354395035",
        ),
        (
            "-7.92281625142643375935439503354e28",
            "-79228162514264337593543950335",
        ),
        ("0.00009999999999999999999999995", "0.0001"),
    ] {
        assert_eq!(render(raw).unwrap(), expected, "{raw}");
    }
    for raw in [
        "79228162514264337593543950336",
        "-7.92281625142643375935439503355e28",
        "1e29",
    ] {
        assert_eq!(render(raw).unwrap_err(), OUTSIDE);
        assert_eq!(render("1.2500").unwrap(), "1.25");
    }
}

#[test]
fn precision_rounding_and_scale_midpoints_match_decimal() {
    for (raw, expected) in [
        ("5e-29", "0"),
        ("6e-29", "1e-28"),
        ("15e-29", "2e-28"),
        ("25e-29", "2e-28"),
        ("35e-29", "4e-28"),
        ("45e-29", "4e-28"),
        ("55e-29", "6e-28"),
        ("1.00000000000000000000000000004", "1"),
        (
            "1.00000000000000000000000000005",
            "1.0000000000000000000000000001",
        ),
        ("0.10000000000000000000000000005", "0.1"),
        (
            "0.12345678901234567890123456785",
            "0.1234567890123456789012345678",
        ),
        (
            "79228162514264337593543950334.5",
            "79228162514264337593543950335",
        ),
    ] {
        assert_eq!(render(raw).unwrap(), expected, "{raw}");
    }
}

#[test]
fn midpoint_positions_count_fractional_leading_zeros_before_exponent_adjustment() {
    for (raw, expected) in [
        ("0.00000000000000000000000000005", "0"),
        ("0.000000000000000000000000000005e1", "1e-28"),
        (
            "-0.00000000000000000000000000000000002654085e12",
            "-2.65409e-23",
        ),
        (
            "0.00000000000000000000000000004814175105E9",
            "4.81417511e-20",
        ),
        ("0.80000000000000000000000000005e1", "8"),
        (
            "0.080000000000000000000000000005e2",
            "8.000000000000000000000000001",
        ),
    ] {
        assert_eq!(render(raw).unwrap(), expected, "{raw}");
    }
}

#[test]
fn long_exponents_and_mantissas_preserve_significant_tails() {
    let huge = "9".repeat(100_000);
    assert_eq!(render(&format!("0e{huge}")).unwrap(), "0");
    assert_eq!(render(&format!("1e-{huge}")).unwrap(), "0");
    assert_eq!(render(&format!("1e{huge}")).unwrap_err(), OUTSIDE);
    assert_eq!(render(&format!("1.25e-{huge}")).unwrap(), "0");
    let zeros = "0".repeat(100_000);
    assert_eq!(
        render(&format!("1e+{zeros}28")).unwrap(),
        "10000000000000000000000000000"
    );
    assert_eq!(render(&format!("0.{zeros}125e100001")).unwrap(), "1.25");
    assert_eq!(render(&format!("125{zeros}e-100002")).unwrap(), "1.25");
    assert_eq!(render(&format!("25{zeros}e-100029")).unwrap(), "2e-28");
    assert_eq!(render(&format!("25{zeros}1e-100030")).unwrap(), "3e-28");
    assert_eq!(render(&format!("0.{zeros}5e99972")).unwrap(), "1e-28");
}

#[test]
fn equivalent_json_numbers_share_the_same_output() {
    for raw in ["125", "125.00", "1.250E+02", "12500e-2", "0.125e003"] {
        assert_eq!(render(raw).unwrap(), "125", "{raw}");
    }
}

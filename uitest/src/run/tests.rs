//! What the report says of a launch.
use super::*;

#[test]
fn a_launch_that_passes_names_its_slow_steps() {
    let case = &crate::cases::all()[0];
    let step = |name: &str, ms| (name.to_owned(), Duration::from_millis(ms));
    let outcome = Outcome {
        case: case.name,
        launch: case.launches[0],
        took: Duration::from_secs(24),
        steps: vec![
            step("click bell", 10_000),
            step("wait idle", 12_340),
            step("state", 3),
        ],
        verdict: Verdict::Ran(Vec::new()),
    };
    assert!(outcome.passed());
    let lines = describe(&outcome, false);
    assert!(lines[0].starts_with("ok "), "{lines:?}");
    assert_eq!(lines[1..], ["  slow: `wait idle` took 12.3 s"]);
}

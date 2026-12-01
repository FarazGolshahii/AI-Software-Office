//! The Phase 1 exit harness (plan P1.10) as tests: the golden scenario reproduces every
//! checkpoint of plan Appendix D on both branches, and the three-agent pipeline builds and
//! tests a small Node.js library with scripted model turns.

use std::path::PathBuf;

use office_daemon::scenario::{self, RunOptions, Speed};

fn fixture(name: &str) -> PathBuf {
    office_testkit::fixture_dir(name)
}

fn options(scenario: PathBuf, branch: Option<&str>) -> RunOptions {
    RunOptions {
        scenario,
        live: false,
        speed: Speed::Instant,
        branch: branch.map(str::to_owned),
        stop_at: None,
        serve: false,
        home: None,
        port: 0,
        json: false,
        dev: false,
    }
}

fn assert_passed(reports: &[scenario::Report]) {
    for r in reports {
        r.print();
        assert!(r.passed(), "{} failed: {:#?}", r.title, r.failures());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn golden_scenario_reproduces_every_checkpoint_on_both_branches() {
    let reports = scenario::run(options(fixture("saas_mvp"), None))
        .await
        .expect("the scenario plays");
    assert_eq!(reports.len(), 2, "happy and runaway");
    assert_passed(&reports);
    let names: Vec<String> = reports
        .iter()
        .flat_map(|r| {
            r.checks
                .iter()
                .map(|c| c.name.split(" · ").next().unwrap_or("").to_owned())
        })
        .collect();
    for checkpoint in [
        "kickoff", "gate", "live", "tap", "warning", "frozen", "done",
    ] {
        assert!(
            names.iter().any(|n| n == checkpoint),
            "{checkpoint} was never checked"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn golden_scenario_is_deterministic_at_a_real_playback_speed() {
    // The same checkpoints at a real playback speed (2000x, so about a second of sleeps): the office
    // clock follows the beats, so the burn rate and the costs do not depend on the speed.
    let mut opts = options(fixture("saas_mvp"), Some("runaway"));
    opts.speed = Speed::Times(2000.0);
    let reports = scenario::run(opts).await.expect("the scenario plays");
    assert_passed(&reports);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn three_agent_pipeline_builds_and_tests_a_node_library() {
    let env: Vec<(String, String)> = std::env::vars().collect();
    if office_sandbox::runner::resolve_program("node", &env, std::path::Path::new(".")).is_none() {
        eprintln!("skipping: Node.js is not installed");
        return;
    }
    let reports = scenario::run(options(fixture("three_agent"), None))
        .await
        .expect("the pipeline runs");
    assert_eq!(reports.len(), 1);
    assert_passed(&reports);
}

use ticad_testkit::boards::BoardBuilder;
use ticad_testkit::saved_bytes;

#[test]
fn scratch_board_cleanup_removes_history_dir() {
    let mut engine = BoardBuilder::new().outline(0.0, 0.0, 40.0, 30.0).build();
    let bytes = saved_bytes(&mut engine);
    assert!(!bytes.is_empty());

    let pid_token = format!("_{}_", std::process::id());
    let leftovers: Vec<String> = std::fs::read_dir(std::env::temp_dir())
        .expect("read temp_dir")
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| {
            name.starts_with(".ticad_testkit_")
                && name.contains(&pid_token)
                && name.ends_with(".ticad-history")
        })
        .collect();

    assert!(
        leftovers.is_empty(),
        "expected no .ticad-history leftovers for pid {}, found: {leftovers:?}",
        std::process::id()
    );
}

//! How long a big scan takes. Run by hand:
//! `cargo test --release -p rigg-core --test projects_speed -- --ignored --nocapture`

#[test]
#[ignore = "measures time"]
fn ten_thousand_folders() {
    let t = tempfile::tempdir().unwrap();
    let (home, code) = (t.path().join("home"), t.path().join("code"));
    for a in 0..100 {
        for b in 0..100 {
            std::fs::create_dir_all(code.join(format!("p{a}/src/f{b}"))).unwrap();
        }
        std::fs::write(code.join(format!("p{a}/.nvmrc")), "20").unwrap();
    }
    std::fs::create_dir_all(&home).unwrap();
    rigg_core::projects::add_folder(&home, &code).unwrap();
    let start = std::time::Instant::now();
    let report = rigg_core::projects::scan(&home).unwrap();
    println!(
        "{} projects in {:?}",
        report.projects.len(),
        start.elapsed()
    );
    assert_eq!(report.projects.len(), 100);
}

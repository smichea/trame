use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};
#[test]
#[ignore = "host linker"]
fn compare_native_and_interpreted_reports_exit_status_and_io() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path();
    let cli = env!("CARGO_BIN_EXE_trame");
    let source = "apps/cadence/main.trame";
    let exe = p.join("cadence");
    let r = Command::new(cli)
        .args(["app", "build", source])
        .arg(&exe)
        .arg("--static")
        .env("XDG_CACHE_HOME", p)
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let input = "cas,avant_ms,apres_ms\na,110,15\nb,900,180\na,90,25\n";
    for native in [true, false] {
        let run = |args: &[&str], data: &str, success: bool| {
            let mut cmd = if native {
                let mut cmd = Command::new(&exe);
                cmd.env_clear();
                cmd
            } else {
                let mut cmd = Command::new(cli);
                cmd.args(["app", "run", source]);
                cmd
            };
            let mut proc = cmd
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            proc.stdin
                .take()
                .unwrap()
                .write_all(data.as_bytes())
                .unwrap();
            let r = proc.wait_with_output().unwrap();
            assert_eq!(
                r.status.success(),
                success,
                "{args:?} {}",
                String::from_utf8_lossy(&r.stderr)
            );
            String::from_utf8(r.stdout).unwrap()
        };
        let report = run(&["-", "-", "80"], input, true);
        assert!(
            report.contains("Gain de 80 %.") && report.contains("| a | 2 | 100 | 20 | 80 % |"),
            "{report}"
        );
        assert_eq!(report, run(&["-", "-", "81"], input, false));
        assert!(run(&["--help"], "", true).contains("gain_minimum"));
        for data in [
            "",
            "a,0,1",
            "a,3,NaN",
            "x,1",
            "|,1,3",
            "a,inf,0",
            "line,5,-2",
        ] {
            run(&[], data, false);
        }
        let path = p.join(format!("report-{native}.md"));
        let file = p.join("input.csv");
        fs::write(&file, input).unwrap();
        let args = [file.to_str().unwrap(), path.to_str().unwrap()];
        run(&args, "", true);
        run(&args, "", false);
        assert_eq!(report, fs::read_to_string(path).unwrap());
    }
}

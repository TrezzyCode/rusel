//! Samples memory of the window, Claude Code and the commands it starts (Linux only).
//! Usage: memlog <window pid> <out.csv>   Columns: ms, then PSS MB of window, Claude Code, commands.
use std::io::Write;
use std::{collections::HashMap, fs, time::{Duration, Instant}};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let root: u32 = a[1].parse().unwrap();
    let mut out = fs::File::create(&a[2]).unwrap();
    let t0 = Instant::now();
    while fs::metadata(format!("/proc/{root}")).is_ok() {
        let mut kids: HashMap<u32, Vec<u32>> = HashMap::new();
        for e in fs::read_dir("/proc").unwrap().flatten() {
            let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
            let Ok(st) = fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
            let Some(pp) = st.rsplit(')').next().and_then(|r| r.split_whitespace().nth(1)?.parse().ok()) else { continue };
            kids.entry(pp).or_default().push(pid);
        }
        let (mut claude, mut tools) = (0, 0);
        for &c in kids.get(&root).into_iter().flatten() {
            claude += pss(c);
            let mut todo = kids.get(&c).cloned().unwrap_or_default();
            while let Some(p) = todo.pop() {
                tools += pss(p);
                todo.extend(kids.get(&p).into_iter().flatten());
            }
        }
        let mb = |k: u64| k as f64 / 1024.0;
        let _ = writeln!(out, "{},{:.1},{:.1},{:.1}", t0.elapsed().as_millis(), mb(pss(root)), mb(claude), mb(tools));
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn pss(pid: u32) -> u64 {
    let Ok(t) = fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) else { return 0 };
    t.lines().find_map(|l| l.strip_prefix("Pss:")?.trim().trim_end_matches(" kB").parse().ok()).unwrap_or(0)
}

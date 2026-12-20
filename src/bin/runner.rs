//! Runs the title once per setting and scene, each in a larp process of its own, and
//! prints what each setting changes against the default.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SCENES: [(&str, &str); 2] = [("objects", "Viele Objekte"), ("streaming", "Textur-Streaming")];
const HELP: &str = "larp-bench --larp <larp.exe> [--compare <larp.exe>] [--set NAME=WERT]... [--runs 5] [--seconds 8]

  --larp      der LARP-Build, der gemessen wird (mit larp-own-title.patch)
  --compare   ein zweiter Build, z. B. mit einer neuen Optimierung
  --set       eine LARP-Variable (mehrere mit Komma), die als eigene Zeile gemessen wird,
              mit --compare auf beiden Builds
              (ohne --set: LARP_FAST_BIND=0)";

struct Case {
    label: String,
    larp: PathBuf,
    cache: &'static str,
    set: Vec<(String, String)>,
}

type Values = BTreeMap<String, f64>;

/// Programs that would take processor time from a measurement: compilers and other larp runs.
fn busy() -> Vec<String> {
    let Ok(out) = Command::new("tasklist").args(["/fo", "csv", "/nh"]).output() else { return Vec::new() };
    let mut names: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| Some(l.split('"').nth(1)?.to_lowercase()))
        .filter(|n| {
            ["rustc.exe", "cargo.exe", "link.exe", "cl.exe", "dxc.exe"].contains(&n.as_str())
                || (n.starts_with("larp") && n != "larp-bench.exe")
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

fn wait_until_quiet() {
    let mut said = false;
    loop {
        let names = busy();
        if names.is_empty() {
            return;
        }
        if !said {
            eprintln!("  warte, bis der Rechner frei ist: {}", names.join(", "));
            said = true;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

fn run(case: &Case, scene: &str, seconds: u32, title: &Path, work: &Path) -> Result<Values, String> {
    let (file, log) = (work.join("result.txt"), work.join("last.log"));
    let _ = std::fs::remove_file(&file);
    let mut c = Command::new(&case.larp);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().to_uppercase().starts_with("LARP_") {
            c.env_remove(name);
        }
    }
    let out = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    c.env("LARP_OWN_TITLE", "1")
        .env("LARP_CACHE_DIR", work.join(case.cache).join("cache"))
        .env("LARP_DATA_DIR", work.join(case.cache).join("data"))
        .env("LARP_CONTROLS", "pad")
        .env("LARP_REFLEX", "off")
        .envs(case.set.iter().map(|(k, v)| (k, v)))
        .arg("run")
        .arg(title)
        .args(["--execute", "--", scene, &seconds.to_string()])
        .arg(&file)
        .stdin(Stdio::null())
        .stderr(out.try_clone().map_err(|e| e.to_string())?)
        .stdout(out);
    let mut child = c.spawn().map_err(|e| format!("{}: {e}", case.larp.display()))?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if started.elapsed() > Duration::from_secs(u64::from(seconds) + 60) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("hängt, beendet".into());
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let said = String::from_utf8_lossy(&std::fs::read(&log).unwrap_or_default()).into_owned();
    if !status.success() {
        return Err(format!("LARP endete mit {status}, siehe {}", log.display()));
    }
    // Frames without their draws are fast and mean nothing.
    if let Some(line) = said.lines().find(|l| l.contains("dropped, ") || l.contains("it is dropped")) {
        return Err(format!("LARP hat Zeichenaufrufe verworfen: {line}"));
    }
    let text = std::fs::read_to_string(&file).map_err(|_| "kein Ergebnis geschrieben".to_string())?;
    Ok(text.lines().filter_map(|l| l.split_once('=')).filter_map(|(k, v)| Some((k.into(), v.parse().ok()?))).collect())
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut larp, mut compare, mut sets, mut runs, mut seconds) = (None, None, Vec::new(), 5usize, 8u32);
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| stop(HELP));
        match a.as_str() {
            "--larp" => larp = Some(PathBuf::from(value())),
            "--compare" => compare = Some(PathBuf::from(value())),
            "--set" => sets.push(
                value()
                    .split(',')
                    .map(|s| s.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())).unwrap_or_else(|| stop(HELP)))
                    .collect::<Vec<_>>(),
            ),
            "--runs" => runs = value().parse().ok().filter(|&n| n > 0).unwrap_or_else(|| stop(HELP)),
            "--seconds" => seconds = value().parse().ok().filter(|&n| n > 0).unwrap_or_else(|| stop(HELP)),
            _ => stop(HELP),
        }
    }
    let Some(larp) = larp else { stop(HELP) };
    if sets.is_empty() {
        sets.push(vec![("LARP_FAST_BIND".into(), "0".into())]);
    }
    let here = std::env::current_exe().expect("own path");
    let title = here.with_file_name("bench-title.exe");
    let root = std::env::current_dir().expect("current folder");
    let work = root.join("work").join("runner");
    for c in ["a", "b"] {
        std::fs::create_dir_all(work.join(c)).expect("work folder");
    }

    let case = |label: &str, larp: &PathBuf, cache, set| Case { label: label.into(), larp: larp.clone(), cache, set };
    // The second line is the first one again: how far two equal runs lie apart.
    let mut cases = vec![case("Standard", &larp, "a", Vec::new()), case("Standard (Kontrolle)", &larp, "a", Vec::new())];
    let name = |set: &[(String, String)]| set.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ");
    cases.extend(sets.iter().map(|set| case(&name(set), &larp, "a", set.clone())));
    if let Some(other) = &compare {
        cases.push(case("Vergleichs-Build", other, "b", Vec::new()));
        cases.extend(sets.iter().map(|set| case(&format!("Vgl. {}", name(set)), other, "b", set.clone())));
    }

    // Shaders and pipelines of every setting into the build's cache first.
    for c in cases.iter().enumerate().filter(|(i, _)| *i != 1).map(|(_, c)| c) {
        for (scene, _) in SCENES {
            wait_until_quiet();
            if let Err(e) = run(c, scene, 1, &title, &work) {
                stop(&format!("{}: {scene}: {e}", c.label));
            }
        }
    }

    let mut got: Vec<Vec<Vec<Values>>> = vec![vec![Vec::new(); cases.len()]; SCENES.len()];
    for round in 0..runs {
        for (s, (scene, _)) in SCENES.iter().enumerate() {
            // Another order each round, so that warming up favours nobody.
            let mut order: Vec<usize> = (0..cases.len()).collect();
            order.rotate_left(round % cases.len());
            if round % 2 == 1 {
                order.reverse();
            }
            for i in order {
                let mut tries = 0;
                let values = loop {
                    tries += 1;
                    wait_until_quiet();
                    let r = run(&cases[i], scene, seconds, &title, &work);
                    let disturbed = busy();
                    match r {
                        Ok(v) if disturbed.is_empty() => break v,
                        Ok(_) if tries < 5 => eprintln!("  gestört durch {}, wird wiederholt", disturbed.join(", ")),
                        Ok(_) => stop("der Rechner wird nicht frei"),
                        Err(e) => stop(&format!("{}: {scene}: {e}", cases[i].label)),
                    }
                };
                eprintln!("Runde {}/{runs}  {scene:<10} {:<50} {:>7.1} FPS", round + 1, cases[i].label, values["fps"]);
                got[s][i].push(values);
            }
        }
    }

    let mut report = String::new();
    let mut scores = vec![1.0f64; cases.len()];
    for (s, (_, name)) in SCENES.iter().enumerate() {
        report += &format!("\n{name}\n{:<50}{:>9}{:>12}{:>14}{:>11}  {}\n", "Einstellung", "FPS", "p99 ms", "Aufnahme ms", "Differenz", "Spanne der Runden");
        let all = |i: usize, key: &str| got[s][i].iter().map(|v| v[key]).collect::<Vec<_>>();
        let change = |i: usize| -> Vec<f64> {
            all(i, "fps").iter().zip(all(0, "fps")).map(|(a, b)| (a / b - 1.0) * 100.0).collect()
        };
        let noise = change(1).into_iter().fold(0.0f64, |m, d| m.max(d.abs()));
        for (i, c) in cases.iter().enumerate() {
            let fps = median(all(i, "fps"));
            scores[i] *= fps;
            report += &format!("{:<50}{fps:>9.1}{:>12.2}{:>14.2}", c.label, median(all(i, "frame_p99")), median(all(i, "record_p50")));
            if i > 0 {
                let d = change(i);
                let (low, high) = d.iter().fold((f64::MAX, f64::MIN), |(l, h), &x| (l.min(x), h.max(x)));
                let mid = median(d);
                let clear = i > 1 && (low > 0.0 || high < 0.0) && mid.abs() > noise;
                let word = if i == 1 { "Rauschen" } else if clear { "deutlich" } else { "im Rauschen" };
                report += &format!("{mid:>+10.1}%  {low:+.1} bis {high:+.1} %, {word}");
            }
            report.push('\n');
        }
    }
    report += "\nLARP-Score (geometrisches Mittel der FPS x 10)\n";
    for (c, s) in cases.iter().zip(&scores) {
        report += &format!("{:<50}{:>9.0}\n", c.label, s.powf(1.0 / SCENES.len() as f64) * 10.0);
    }
    println!("{report}");
    let results = root.join("results");
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut raw = String::from("scene,case,round,fps,frame_p50,frame_p99,record_p50\n");
    for (s, (scene, _)) in SCENES.iter().enumerate() {
        for (i, c) in cases.iter().enumerate() {
            for (r, v) in got[s][i].iter().enumerate() {
                raw += &format!("{scene},{},{},{},{},{},{}\n", c.label, r + 1, v["fps"], v["frame_p50"], v["frame_p99"], v["record_p50"]);
            }
        }
    }
    if let Err(e) = std::fs::create_dir_all(&results)
        .and_then(|()| std::fs::write(results.join(format!("{stamp}.txt")), &report))
        .and_then(|()| std::fs::write(results.join(format!("{stamp}.csv")), raw))
    {
        eprintln!("Ergebnis nicht gespeichert: {e}");
    }
}

fn stop(why: &str) -> ! {
    eprintln!("{why}");
    std::process::exit(1)
}

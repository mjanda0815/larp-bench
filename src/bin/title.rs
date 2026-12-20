//! The benchmark title: `larp run bench-title.exe --execute -- <scene> <seconds> <result file>`.
use larp_bench::gfx::{Gfx, memory, pages};
use larp_bench::shader;
use std::time::{Duration, Instant};

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
const TEXTURES: u32 = 512;
const SIZE: u32 = 256;
const MIPS: u32 = 9;
/// Level 0 is the last and largest part of a texture's memory.
const TOP: usize = (SIZE * SIZE * 4) as usize;
/// All levels; the small ones share one 4 KiB block before the rest.
const BYTES: usize = 4096 * (1 + 1 + 4 + 16 + 64);
const WARM_UP: Duration = Duration::from_secs(3);

struct Scene {
    draws: u32,
    /// Draws in a row with one texture.
    run: u32,
    /// Textures whose top level arrives or leaves, a frame.
    streamed: u32,
}

fn scene(name: &str) -> Option<Scene> {
    match name {
        "objects" => Some(Scene { draws: 12_000, run: 8, streamed: 0 }),
        "streaming" => Some(Scene { draws: 6_000, run: 8, streamed: 32 }),
        _ => None,
    }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn main() {
    // Rust reads the process's own command line, which is larp's: ours is behind its `--`.
    let all: Vec<String> = std::env::args().skip(1).collect();
    let from = all.iter().position(|a| a == "--").map_or(0, |i| i + 1);
    let args = &all[from..];
    let name = args.first().map_or("objects", String::as_str);
    let seconds: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let Some(scene) = scene(name) else {
        println!("bench: unknown scene {name}");
        std::process::exit(2);
    };
    // The textures' own views, then each frame's tables.
    let tables = scene.draws.div_ceil(scene.run);
    let g = Gfx::new(WIDTH, HEIGHT, TEXTURES + 3 * tables);
    println!("bench: device made");
    let targets = [g.target(), g.target(), g.target()];
    let lists = [g.list(), g.list()];
    let fence = g.fence();
    let (vs, ps) = (shader::vertex(), shader::pixel());
    let pipelines: Vec<_> = [15, 7, 11, 13].iter().map(|&mask| g.pipeline(&vs, &ps, mask)).collect();

    let block = BYTES.next_multiple_of(64 << 10);
    let pool = memory(block * TEXTURES as usize, false);
    let colour = |t: u32| [64 + (t * 37 % 190) as u8, 64 + (t * 91 % 190) as u8, 64 + (t * 151 % 190) as u8, 255];
    let fill = |t: u32, from: usize, to: usize| {
        // SAFETY: inside texture `t`'s block.
        unsafe {
            let at = pool.add(block * t as usize + from).cast::<u32>();
            std::slice::from_raw_parts_mut(at, (to - from) / 4).fill(u32::from_le_bytes(colour(t)));
        }
    };
    // The top level arrives with its texels, or its pages go.
    let top = |t: u32, there: bool| {
        // SAFETY: inside texture `t`'s block.
        pages(unsafe { pool.add(block * t as usize + BYTES - TOP) }, TOP, there);
        if there {
            fill(t, BYTES - TOP, BYTES);
        }
    };
    let place = |t: u32| {
        // SAFETY: inside the pool.
        g.place(t, unsafe { pool.add(block * t as usize) }, SIZE, MIPS);
    };
    for t in 0..TEXTURES {
        fill(t, 0, BYTES - TOP);
        top(t, scene.streamed == 0 || t % 2 == 0);
        place(t);
    }
    println!("bench: scene {name} starts");

    let started = Instant::now();
    let (mut frames, mut works) = (Vec::new(), Vec::new());
    let (mut frame, mut streamed) = (0u64, 0u32);
    let mut last = Instant::now();
    let mut measured: Option<Instant> = None;
    loop {
        let list = &lists[(frame % 2) as usize];
        let target = &targets[(frame % 3) as usize];
        if frame >= 2 {
            fence.wait(frame - 1);
        }
        let work = Instant::now();
        list.begin(&g, target, [0.05, 0.06, 0.09, 1.0]);
        let every = if scene.streamed == 0 { u32::MAX } else { scene.draws / scene.streamed };
        let columns = 160;
        for d in 0..scene.draws {
            if d % 512 == 0 {
                list.pipeline(pipelines[(d / 512 % 4) as usize]);
            }
            if d % scene.run == 0 {
                let (n, of_frame) = (d / scene.run, (frame % 3) as u32 * tables);
                list.table(1, g.fill_table(TEXTURES + of_frame + n, n % TEXTURES));
            }
            if d % every == every / 2 {
                // Round after round: the even half loses its top level while the odd one gains it.
                let t = streamed % TEXTURES;
                let there = (t + streamed / TEXTURES) % 2 == 1;
                top(t, there);
                place(t);
                streamed = streamed.wrapping_add(1);
            }
            let (x, y) = ((d % columns) as f32, (d / columns) as f32);
            let rows = scene.draws.div_ceil(columns) as f32;
            let wave = ((frame as f32) * 0.02 + x * 0.1).sin() * 0.004;
            list.constants(&[-0.98 + x * 1.96 / columns as f32, -0.95 + y * 1.9 / rows + wave, 1.6 / columns as f32, 0.0]);
            list.draw(3);
        }
        list.end(target);
        let recorded = work.elapsed();
        frame += 1;
        g.submit(list, &fence, frame);
        g.present(target);
        let now = Instant::now();
        let whole = now - last;
        last = now;
        match measured {
            None if now - started >= WARM_UP => measured = Some(now),
            None => {}
            Some(since) => {
                frames.push(whole.as_secs_f64() * 1e3);
                works.push(recorded.as_secs_f64() * 1e3);
                if (now - since).as_secs_f64() >= seconds {
                    break;
                }
            }
        }
    }
    fence.wait(frame);
    let total: f64 = frames.iter().sum();
    let count = frames.len() as f64;
    frames.sort_by(f64::total_cmp);
    works.sort_by(f64::total_cmp);
    let text = format!(
        "scene={name}\nframes={count}\nfps={:.3}\nframe_p50={:.4}\nframe_p99={:.4}\nrecord_p50={:.4}\n",
        count * 1e3 / total,
        percentile(&frames, 0.5),
        percentile(&frames, 0.99),
        percentile(&works, 0.5),
    );
    print!("{text}");
    if let Some(file) = args.get(2)
        && let Err(e) = std::fs::write(file, &text)
    {
        println!("bench: {file} not written: {e}");
        std::process::exit(4);
    }
    std::process::exit(0);
}

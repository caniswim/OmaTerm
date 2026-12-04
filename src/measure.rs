use std::{
    io::{Read, Write},
    sync::Mutex,
};

struct Sample {
    id: u64,
    ns: u64,
    refresh: u32,
}
static SAMPLES: Mutex<Vec<Sample>> = Mutex::new(Vec::new());
#[unsafe(no_mangle)]
extern "C" fn mt_presented(id: u64, ns: u64, refresh: u32) {
    if let Ok(mut samples) = SAMPLES.lock() {
        samples.push(Sample { id, ns, refresh });
    }
}

unsafe extern "C" {
    fn mt_clock_ns() -> u64;
}

#[derive(Default)]
pub struct Probe {
    // Clock supplied by wp_presentation. The private child acknowledges input
    // after writing its echo, so an earlier, unrelated frame cannot count.
    sent: Vec<(usize, u64)>,
}
impl Probe {
    pub fn sent(&mut self, phase: usize) {
        self.sent.push((phase, unsafe { mt_clock_ns() }));
    }
    pub fn frame(&self, phase: usize, title: &str) -> u64 {
        ((phase as u64) << 48)
            | title
                .strip_prefix("mt-probe-")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0)
    }
}

// Use a private PTY child. Drive exactly the same input, parser and render path as normal.
pub fn child() -> Result<(), String> {
    let mut term = std::mem::MaybeUninit::uninit();
    unsafe {
        if libc::tcgetattr(0, term.as_mut_ptr()) != 0 {
            return Err("benchmark requires a PTY".into());
        }
        let mut term = term.assume_init();
        libc::cfmakeraw(&mut term);
        if libc::tcsetattr(0, libc::TCSANOW, &term) != 0 {
            return Err("tcsetattr failed".into());
        }
    }
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    output
        .write_all(b"OmaTerm\r\n$ ")
        .map_err(|e| e.to_string())?;
    let mut size = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    unsafe {
        libc::ioctl(0, libc::TIOCGWINSZ, &mut size);
    }
    let row = "abcdefghijklmnopqrstuvwx 123456 ".repeat(usize::from(size.ws_col) / 32 + 1);
    let fill = &row[..usize::from(size.ws_col.saturating_sub(6))];
    for _ in 0..size.ws_row {
        write!(output, "\r\n{fill}").map_err(|e| e.to_string())?;
    }
    write!(output, "\r\n$ ").map_err(|e| e.to_string())?;
    let mut ack = 0u64;
    output.flush().map_err(|e| e.to_string())?;
    let mut bytes = [0u8; 128];
    let mut line = 0u64;
    loop {
        let n = input.read(&mut bytes).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        for &b in &bytes[..n] {
            match b {
                127 => output.write_all(b"\x08 \x08"),
                13 => {
                    line += 1;
                    write!(
                        output,
                        "\r\n\x1b[36m{line:05}\x1b[0m  Metalterm  \x1b[32mWayland\x1b[0m  Vulkan"
                    )
                }
                other => output.write_all(&[other]),
            }
            .map_err(|e| e.to_string())?;
            ack += 1;
            write!(output, "\x1b]2;mt-probe-{ack}\x07").map_err(|e| e.to_string())?;
        }
        output.flush().map_err(|e| e.to_string())?;
    }
}

pub fn workload(now: u32) -> (usize, u32, &'static [u8]) {
    match now {
        0..700 => (0, 50, b""),
        700..2700 => (1, 50, b"a"),
        2700..4700 => (2, 50, b"\x7f"),
        4700..7500 => (3, 16, b"\r"),
        _ => (0, 50, b""),
    }
}

pub fn report(probe: &Probe) -> Result<(), String> {
    let v = SAMPLES.lock().unwrap();
    let mut ok = true;
    let mut times: Vec<_> = v.iter().filter(|s| s.ns != 0).collect();
    times.sort_by_key(|s| s.ns);
    for (phase, name) in [(1, "type"), (2, "erase"), (3, "scroll")] {
        let subset: Vec<_> = v.iter().filter(|s| s.id >> 48 == phase).collect();
        let mut presented: Vec<_> = subset.iter().filter(|s| s.ns > 0).collect();
        presented.sort_by_key(|s| s.ns);
        let samples: Vec<_> = probe
            .sent
            .iter()
            .enumerate()
            .filter(|(_, (ph, _))| *ph == phase as usize)
            .collect();
        let mut latencies: Vec<_> = samples
            .iter()
            .filter_map(|(i, (_, time))| {
                times
                    .iter()
                    .find(|s| s.id & 0x0000_ffff_ffff_ffff > *i as u64 && s.ns >= *time)
                    .map(|s| (s.ns - *time) as f64 / 1e6)
            })
            .collect();
        latencies.sort_by(f64::total_cmp);
        if let Some(&max) = latencies.last() {
            let q = |p: f64| latencies[((latencies.len() - 1) as f64 * p).round() as usize];
            println!(
                "{name}: inputs={}/{} send_to_present_p50_ms={:.2} p95_ms={:.2} max_ms={max:.2}",
                latencies.len(),
                samples.len(),
                q(0.5),
                q(0.95)
            );
        }
        if latencies.len() != samples.len() {
            ok = false;
        }
        let dropped = subset.len() - presented.len();
        if presented.len() < 2 {
            eprintln!("{name}: insufficient compositor presentation feedback");
            ok = false;
            continue;
        }
        let mut delta: Vec<_> = presented
            .windows(2)
            .map(|p| (p[1].ns - p[0].ns) as f64 / 1e6)
            .collect();
        let fps = delta.len() as f64 * 1000. / delta.iter().sum::<f64>();
        delta.sort_by(f64::total_cmp);
        let p = |q: f64| delta[((delta.len() - 1) as f64 * q).round() as usize];
        println!(
            "{name}: frames={} discarded={dropped} fps={fps:.2} p50_ms={:.3} p95_ms={:.3} p99_ms={:.3} max_gap_ms={:.3} refresh_ms={:.3}",
            presented.len(),
            p(0.5),
            p(0.95),
            p(0.99),
            p(1.0),
            presented[0].refresh as f64 / 1e6
        );
    }
    if ok {
        Ok(())
    } else {
        Err("No usable presentation feedback for every phase".into())
    }
}

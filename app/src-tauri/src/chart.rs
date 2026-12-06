//! Pixel renderer for the mini speed chart shown in the taskbar thumbnail.
//!
//! Like the chart in Windows' own copy dialog: the x axis is progress (0-100%),
//! the y axis is speed, the area under the speed curve is filled and the part
//! of the background already completed is tinted. Text is drawn on top by the
//! Windows code (GDI), in the band left free at the top.

/// One sample: progress in 0..=1 and speed in bytes per second.
pub type Sample = (f64, f64);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChartData {
    pub title: String,
    pub subtitle: String,
    pub progress: f64,
    pub paused: bool,
    pub samples: Vec<Sample>,
}

/// Height in pixels of the text band at the top for a thumbnail of height `h`.
pub fn text_band(h: usize) -> usize {
    (h * 38 / 100).max(14)
}

const BG: u32 = 0x1c2220;
const DONE_BG: u32 = 0x22332f;
const GRID: u32 = 0x2d3532;
const FILL: u32 = 0x2f8f80;
const LINE: u32 = 0x5fd3c0;
const FILL_PAUSED: u32 = 0x8a6a2c;
const LINE_PAUSED: u32 = 0xf0b35a;

/// Renders `w` x `h` pixels, top-down, as 0x00RRGGBB.
pub fn render(w: usize, h: usize, data: &ChartData) -> Vec<u32> {
    let mut px = vec![BG; w * h];
    if w < 4 || h < 4 {
        return px;
    }
    let top = text_band(h);
    let chart_h = h.saturating_sub(top + 2).max(1);
    let base = top + chart_h; // bottom row of the chart (exclusive)
    let progress = data.progress.clamp(0.0, 1.0);
    let done_x = (progress * w as f64).round() as usize;

    // Completed part of the background, and a light grid.
    for y in top..base {
        for x in 0..done_x.min(w) {
            px[y * w + x] = DONE_BG;
        }
    }
    for i in 1..4 {
        let y = top + chart_h * i / 4;
        for x in 0..w {
            px[y * w + x] = blend(px[y * w + x], GRID, 0.7);
        }
    }

    // Speed per column: carry the last sample forward, up to the current progress.
    let max_speed = data.samples.iter().map(|s| s.1).fold(0.0f64, f64::max).max(1.0) * 1.15;
    let mut cols = vec![None::<f64>; w];
    for &(p, s) in &data.samples {
        let x = ((p.clamp(0.0, 1.0)) * (w - 1) as f64).round() as usize;
        cols[x] = Some(cols[x].map_or(s, |v: f64| v.max(s)));
    }
    let (fill, line) = if data.paused { (FILL_PAUSED, LINE_PAUSED) } else { (FILL, LINE) };
    let mut last: Option<f64> = None;
    let mut prev_y: Option<usize> = None;
    let first_x = data.samples.first().map(|s| (s.0.clamp(0.0, 1.0) * (w - 1) as f64).round() as usize);
    for x in 0..done_x.min(w) {
        if let Some(v) = cols[x] {
            last = Some(v);
        }
        let Some(speed) = last else { continue };
        if first_x.is_some_and(|f| x < f) {
            continue;
        }
        let bar = ((speed / max_speed) * chart_h as f64).round() as usize;
        let y_top = base - bar.min(chart_h);
        for y in y_top..base {
            px[y * w + x] = blend(px[y * w + x], fill, 0.85);
        }
        // 2px line, joined vertically to the previous column.
        let (a, b) = match prev_y {
            Some(py) => (py.min(y_top), py.max(y_top)),
            None => (y_top, y_top),
        };
        for y in a.saturating_sub(1)..=(b + 1).min(base - 1) {
            if y >= top {
                px[y * w + x] = line;
            }
        }
        prev_y = Some(y_top);
    }

    // Progress cursor.
    if done_x > 0 && done_x < w {
        for y in top..base {
            px[y * w + done_x] = blend(px[y * w + done_x], line, 0.5);
        }
    }

    // Thin progress bar under the chart.
    for y in base..h.min(base + 2) {
        for x in 0..w {
            px[y * w + x] = if x < done_x { line } else { GRID };
        }
    }
    px
}

fn blend(a: u32, b: u32, t: f64) -> u32 {
    let ch = |c: u32, s: u32| -> u32 {
        let x = ((c >> s) & 0xff) as f64;
        let y = ((b >> s) & 0xff) as f64;
        ((x + (y - x) * t).round() as u32) << s
    };
    ch(a, 16) | ch(a, 8) | ch(a, 0)
}

/// Keeps the sample list short: when it grows past `max`, drop every other point.
pub fn push_sample(samples: &mut Vec<Sample>, sample: Sample, max: usize) {
    if let Some(last) = samples.last() {
        if sample.0 < last.0 - 1e-9 {
            samples.clear(); // progress went backwards: a new set of jobs
        }
    }
    samples.push(sample);
    if samples.len() > max {
        let mut i = 0;
        samples.retain(|_| {
            i += 1;
            i % 2 == 1
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(progress: f64, n: usize) -> ChartData {
        let samples = (0..n)
            .map(|i| {
                let p = progress * i as f64 / (n - 1) as f64;
                (p, 100e6 + 60e6 * (i as f64 / 5.0).sin())
            })
            .collect();
        ChartData { title: "Foto".into(), subtitle: "42%".into(), progress, paused: false, samples }
    }

    #[test]
    fn renders_completed_area_only() {
        let (w, h) = (200, 110);
        let px = render(w, h, &data(0.5, 80));
        let row = h - 6;
        assert_ne!(px[row * w + 40], BG, "completed part is drawn");
        assert_eq!(px[row * w + 160], BG, "future part stays empty");
        assert_eq!(px.len(), w * h);
    }

    #[test]
    fn tiny_or_empty_inputs_do_not_panic() {
        render(1, 1, &ChartData::default());
        render(50, 30, &ChartData::default());
        render(50, 30, &ChartData { progress: 1.0, samples: vec![(1.0, 5.0)], ..Default::default() });
    }

    #[test]
    fn samples_reset_and_thin_out() {
        let mut s = Vec::new();
        for i in 0..100 {
            push_sample(&mut s, (i as f64 / 100.0, 1.0), 64);
        }
        assert!(s.len() <= 64);
        push_sample(&mut s, (0.0, 1.0), 64);
        assert_eq!(s.len(), 1);
    }

    /// `cargo test -p zcopier dump_chart -- --ignored` writes target/chart.ppm to look at.
    #[test]
    #[ignore]
    fn dump_chart() {
        let (w, h) = (320, 180);
        let px = render(w, h, &data(0.62, 150));
        let mut out = format!("P6 {w} {h} 255\n").into_bytes();
        for p in px {
            out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
        std::fs::write(std::env::temp_dir().join("chart.ppm"), out).unwrap();
    }
}

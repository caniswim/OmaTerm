//! Grid entrance, translated from Metalterm shaders/keypress.h.
//! Keep the shader's f32 arithmetic and its fixed four Newton iterations.
use super::variants::Keypress;

#[derive(Clone, Copy, Debug)]
pub struct Entrance {
    pub alpha: f32,
    pub offset: [f32; 2],
    pub scale: [f32; 2],
    pub anchor: [f32; 2],
    pub warm: f32,
}

impl Default for Entrance {
    fn default() -> Self {
        Self {
            alpha: 1.0,
            offset: [0.0; 2],
            scale: [1.0; 2],
            anchor: [0.5; 2],
            warm: 0.0,
        }
    }
}

fn bezier(c: [f32; 4], t: f32) -> f32 {
    if t <= 0.0 || t >= 1.0 {
        return t.clamp(0.0, 1.0);
    }
    let mut u = t;
    for _ in 0..4 {
        let v = 1.0 - u;
        let x = 3.0 * v * v * u * c[0] + 3.0 * v * u * u * c[2] + u * u * u;
        let dx = 3.0 * v * v * c[0] + 6.0 * v * u * (c[2] - c[0]) + 3.0 * u * u * (1.0 - c[2]);
        if dx.abs() < 1e-6 {
            break;
        }
        u = (u - (x - t) / dx).clamp(0.0, 1.0);
    }
    let v = 1.0 - u;
    3.0 * v * v * u * c[1] + 3.0 * v * u * u * c[3] + u * u * u
}

pub(super) fn entrance(kind: Keypress, age: f32, speed: f32, cell: [f32; 2]) -> Entrance {
    let mut e = Entrance::default();
    if speed <= 0.0 {
        return e;
    }
    let t = (age / (kind.longest_seconds() as f32 * speed)).clamp(0.0, 1.0);
    let ease = || bezier([0.2, 0.85, 0.25, 1.0], t);
    match kind {
        Keypress::Off | Keypress::Echo => (),
        Keypress::Fade => e.alpha = t,
        Keypress::Rise => {
            let p = ease();
            e.alpha = p;
            e.offset[1] = (1.0 - p) * (5.0 / 24.0) * cell[1];
        }
        Keypress::Pop => {
            e.alpha = 0.35 + 0.65 * (t * 2.0).min(1.0);
            e.scale = [1.4 + (1.0 - 1.4) * bezier([0.3, 1.3, 0.5, 1.0], t); 2];
        }
        Keypress::Extrude => {
            let p = ease();
            e.alpha = p;
            e.offset[0] = (1.0 - p) * cell[0];
        }
        Keypress::Heat => {
            let s = ((t - 0.2) / 0.8).clamp(0.0, 1.0);
            e.warm = 1.0 - s * s * (3.0 - 2.0 * s);
        }
        Keypress::Drop => {
            let p = bezier([0.3, 1.2, 0.5, 1.0], t);
            e.alpha = (t * 3.0).min(1.0);
            e.offset[1] = ((p - 1.0) * (7.0 / 24.0)
                + ((t / 0.72).min(1.0) * std::f32::consts::PI).sin() * (1.0 - t) / 24.0)
                * cell[1];
        }
        Keypress::Ink => e.alpha = 0.1 + 0.9 * ease(),
        Keypress::Squeeze => {
            let p = ease();
            e.alpha = 0.5 + 0.5 * p;
            e.scale[0] = 0.12 + 0.88 * p;
            e.anchor[0] = 0.0;
        }
    }
    e
}

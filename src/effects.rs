use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Animation {
    pub enter: String,
    pub exit: String,
    pub in_ms: u64,
    pub out_ms: u64,
    #[serde(default)]
    pub offset_ms: i64,
    #[serde(default)]
    pub total_ms: u64,
}
#[derive(Debug, Clone, Copy, Serialize)]
pub struct AnimationPose {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub opacity: f64,
}
impl Default for AnimationPose {
    fn default() -> Self {
        Self {
            x: 0.,
            y: 0.,
            scale: 1.,
            opacity: 1.,
        }
    }
}
fn preset(name: &str, t: f64) -> AnimationPose {
    let u = t.clamp(0., 1.);
    let e = 1. - (1. - u).powi(3);
    let mut p = AnimationPose::default();
    p.opacity = if name == "none" {
        1.
    } else {
        (u * 2.5).min(1.)
    };
    match name {
        "fade" => p.opacity = e,
        "rise" => p.y = 0.08 * (1. - e),
        "slide-left" => p.x = -0.12 * (1. - e),
        "slide-right" => p.x = 0.12 * (1. - e),
        "soft-pop" => {
            let a = u - 1.;
            p.scale = 0.84 + 0.16 * (1. + 2.4 * a * a * a + 1.4 * a * a);
        }
        "float" => {
            p.y = 0.035 * (1. - e);
            p.scale = 0.97 + 0.03 * e;
        }
        "zoom" => p.scale = 1.08 - 0.08 * e,
        _ => {}
    }
    p
}
pub fn animation(a: Option<&Animation>, time: u64, length: u64) -> AnimationPose {
    let Some(a) = a else {
        return AnimationPose::default();
    };
    let at = time as f64 + a.offset_ms as f64;
    let total = if a.total_ms > 0 { a.total_ms } else { length } as f64;
    let i = preset(&a.enter, if a.in_ms > 0 { at / a.in_ms as f64 } else { 1. });
    let o = preset(
        &a.exit,
        if a.out_ms > 0 {
            (total - at) / a.out_ms as f64
        } else {
            1.
        },
    );
    AnimationPose {
        x: i.x + o.x,
        y: i.y + o.y,
        scale: i.scale * o.scale,
        opacity: i.opacity * o.opacity,
    }
}
pub fn valid_animation(a: Option<&Animation>) -> bool {
    a.is_none_or(|a| {
        [&a.enter, &a.exit].iter().all(|s| {
            [
                "none",
                "fade",
                "rise",
                "slide-left",
                "slide-right",
                "soft-pop",
                "float",
                "zoom",
            ]
            .contains(&s.as_str())
        }) && a.in_ms <= 10000
            && a.out_ms <= 10000
    })
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mask {
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub feather: f64,
    pub invert: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChromaKey {
    pub color: String,
    pub tolerance: f64,
    pub softness: f64,
    pub spill: f64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeedPoint {
    pub at: f64,
    pub speed: f64,
}
fn integral(a: f64, b: f64, span: f64) -> f64 {
    if (b - a).abs() < 1e-9 {
        span / a
    } else {
        span * (b / a).ln() / (b - a)
    }
}
pub fn timeline_ms(keys: &[SpeedPoint], size: f64, speed: f64) -> f64 {
    if keys.len() < 2 {
        return size / speed;
    }
    keys.windows(2)
        .map(|k| integral(k[0].speed, k[1].speed, (k[1].at - k[0].at) * size))
        .sum()
}
pub fn source_ms(keys: &[SpeedPoint], size: f64, speed: f64, elapsed: f64) -> f64 {
    if keys.len() < 2 {
        return elapsed * speed;
    }
    let mut time = elapsed;
    for k in keys.windows(2) {
        let a = &k[0];
        let b = &k[1];
        let span = (b.at - a.at) * size;
        let length = integral(a.speed, b.speed, span);
        if time <= length {
            let d = b.speed - a.speed;
            return a.at * size
                + if d.abs() < 1e-9 {
                    time * a.speed
                } else {
                    span * a.speed * (time * d / span).exp_m1() / d
                };
        }
        time -= length;
    }
    size
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ramp_clock_integrates_and_inverts() {
        let keys = vec![
            SpeedPoint { at: 0., speed: 0.5 },
            SpeedPoint { at: 1., speed: 2. },
        ];
        let length = timeline_ms(&keys, 4000., 1.);
        assert!((length - 4000. * 4_f64.ln() / 1.5).abs() < 1e-8);
        assert!((source_ms(&keys, 4000., 1., length) - 4000.).abs() < 1e-8);
        assert!(source_ms(&keys, 4000., 1., 1000.) < 1000.);
    }
    #[test]
    fn procedural_motion_keeps_phase_and_settles() {
        let a = Animation {
            enter: "soft-pop".into(),
            exit: "fade".into(),
            in_ms: 320,
            out_ms: 220,
            offset_ms: 0,
            total_ms: 2000,
        };
        assert_eq!(animation(Some(&a), 0, 2000).opacity, 0.);
        assert_eq!(animation(Some(&a), 600, 2000).scale, 1.);
        let original = animation(Some(&a), 200, 2000);
        let mut cut = a.clone();
        cut.offset_ms = 100;
        let sliced = animation(Some(&cut), 100, 1900);
        assert_eq!(original.scale, sliced.scale);
        assert_eq!(original.opacity, sliced.opacity);
        assert!(valid_animation(Some(&cut)));
    }
}

//! The illustration is generated locally, once per window. No fonts or images are fetched.
//! A "thought flame": an iridescent blob that keeps reorganising itself, fast and organic. (v3)
use std::{f64::consts::TAU, fmt::Write};

/// One closed organic contour: Catmull-Rom through wobbled points, turned into a cubic path.
fn blob(seed: f64, radius: f64) -> String {
    const N: usize = 7;
    let mut pts = [(0.0f64, 0.0f64); N];
    for (i, p) in pts.iter_mut().enumerate() {
        let i = i as f64;
        let angle = TAU * i / N as f64;
        let wobble = 0.24 * (seed + i * 1.7).sin()
            + 0.13 * (seed * 1.9 + i * 0.8).cos()
            + 0.07 * (seed * 3.1 + i * 2.6).sin();
        let r = radius * (1.0 + wobble);
        *p = (r * angle.cos(), r * angle.sin());
    }
    let at = |k: usize| pts[k % N];
    let mut d = String::new();
    let start = at(0);
    let _ = write!(d, "M{:.1} {:.1}", start.0, start.1);
    for i in 0..N {
        let (p0, p1, p2, p3) = (at(i), at(i + 1), at(i + 2), at(i + 3));
        let c1 = (p1.0 + (p2.0 - p0.0) / 6.0, p1.1 + (p2.1 - p0.1) / 6.0);
        let c2 = (p2.0 - (p3.0 - p1.0) / 6.0, p2.1 - (p3.1 - p1.1) / 6.0);
        let _ = write!(
            d,
            "C{:.1} {:.1} {:.1} {:.1} {:.1} {:.1}",
            c1.0, c1.1, c2.0, c2.1, p2.0, p2.1
        );
    }
    d.push('Z');
    d
}

pub fn illustration() -> String {
    // Five seeds, the last one closing the loop so the morph never snaps.
    let phases: [f64; 5] = [0.0, 1.37, 2.74, 4.11, 0.0];
    let shapes: [String; 5] = phases.map(|s| blob(s, 112.0));
    let halo: [String; 5] = phases.map(|s| blob(s + 2.2, 150.0));
    let morph = |vs: &[String; 5]| {
        vs.iter()
            .map(|v| v.as_str())
            .collect::<Vec<_>>()
            .join(";")
    };
    let mut svg = String::from(
        r##"<svg viewBox="-320 -145 640 290" aria-hidden="true">
<defs>
<linearGradient id="silk" gradientUnits="userSpaceOnUse" x1="-140" y1="-140" x2="140" y2="140">
<stop stop-color="#6ce2ff"/><stop offset=".38" stop-color="#8f8bff"/><stop offset=".68" stop-color="#c493ff"/><stop offset="1" stop-color="#ffa3cd"/>
</linearGradient>
<radialGradient id="heart">
<stop stop-color="#f6f2ff" stop-opacity=".95"/><stop offset=".4" stop-color="#bda7ff" stop-opacity=".5"/><stop offset="1" stop-color="#875aff" stop-opacity="0"/>
</radialGradient>
<radialGradient id="mist"><stop stop-color="#875aff" stop-opacity=".14"/><stop offset="1" stop-color="#875aff" stop-opacity="0"/></radialGradient>
<filter id="glow" x="-40%" y="-40%" width="180%" height="180%"><feGaussianBlur stdDeviation="8"/></filter>
</defs><g class="motes">"##,
    );
    for i in 0..140 {
        let t = i as f64 * 2.39996;
        let d = 0.42 + 0.58 * ((i as f64 * 0.87437).fract());
        let x = 308.0 * d * t.cos();
        let y = 138.0 * d * t.sin();
        let _ = write!(
            svg,
            r##"<circle cx="{x:.1}" cy="{y:.1}" r="{:.1}" fill="#c7bcff" opacity="{:.2}"/>"##,
            0.4 + 0.7 * (t * 2.3).sin().abs().powi(5),
            0.12 + 0.34 * t.cos().powi(2)
        );
    }
    svg.push_str(r##"</g><g class="globe">"##);
    let _ = write!(
        svg,
        r##"<path class="halo" fill="url(#mist)" d="{h0}"><animate attributeName="d" dur="4.4s" repeatCount="indefinite" calcMode="spline" keyTimes="0;0.25;0.5;0.75;1" keySplines="0.4 0 0.6 1;0.4 0 0.6 1;0.4 0 0.6 1;0.4 0 0.6 1" values="{hv}"/></path>"##,
        h0 = halo[0],
        hv = morph(&halo)
    );
    let _ = write!(
        svg,
        r##"<path fill="none" stroke="url(#silk)" stroke-width="11" opacity=".3" filter="url(#glow)" d="{b0}"><animate attributeName="d" dur="4.4s" repeatCount="indefinite" calcMode="spline" keyTimes="0;0.25;0.5;0.75;1" keySplines="0.4 0 0.6 1;0.4 0 0.6 1;0.4 0 0.6 1;0.4 0 0.6 1" values="{bv}"/></path>"##,
        b0 = shapes[0],
        bv = morph(&shapes)
    );
    let _ = write!(
        svg,
        r##"<path fill="url(#silk)" fill-opacity=".13" stroke="url(#silk)" stroke-width="1.4" d="{b0}"><animate attributeName="d" dur="4.4s" repeatCount="indefinite" calcMode="spline" keyTimes="0;0.25;0.5;0.75;1" keySplines="0.4 0 0.6 1;0.4 0 0.6 1;0.4 0 0.6 1;0.4 0 0.6 1" values="{bv}"/></path>
<circle class="core" r="30" fill="url(#heart)"/>
</g></svg>"##,
        b0 = shapes[0],
        bv = morph(&shapes)
    );
    svg
}
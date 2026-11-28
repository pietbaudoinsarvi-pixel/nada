//! The Kala ripple pool: six golden nodes, the cycle orbit or mycelium filaments,
//! and the rings every strike leaves, drawn from a live snapshot. The rack card and
//! the stillness share it; a hand in it drops stones.
use crate::theme::{BONE, GOLD, SAFFRON};
use eframe::egui::{Color32, Painter, Pos2, Rect, Response, Shape, Stroke, vec2};
use nada_core::devices::kala::{KalaEngine, KalaSnapshot, NODES};
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    sync::LazyLock,
};

/// Velocity of a tapped stone, and of the stones a dragging hand leaves behind.
const TAP: f32 = 0.9;
const TRAIL: f32 = 0.6;
/// How far, as a fraction of the pool, a drag travels between stones.
const STRIDE: f32 = 0.09;

/// The pool of a Kala that has not been heard yet.
pub fn resting() -> KalaSnapshot {
    static REST: LazyLock<KalaSnapshot> = LazyLock::new(|| KalaEngine::new().snapshot());
    *REST
}

/// Where `pointer` lies in the pool, x right and y down, clamped to its edges.
pub fn xy(pool: Rect, pointer: Pos2) -> [f32; 2] {
    let at = (pointer - pool.min) / pool.size();
    [at.x, at.y].map(|v| if v.is_finite() { v.clamp(0., 1.) } else { 0.5 })
}

/// The stone the hand drops this frame, if any: a tap, the start of a drag, and
/// one every stride along it. `last` remembers where the previous one fell.
pub fn stone(response: &Response, pool: Rect, last: &mut [f32; 2]) -> Option<([f32; 2], f32)> {
    let at = xy(pool, response.interact_pointer_pos()?);
    let velocity = if response.clicked() || response.drag_started() {
        TAP
    } else if response.dragged() && (at[0] - last[0]).hypot(at[1] - last[1]) > STRIDE {
        TRAIL
    } else {
        return None;
    };
    *last = at;
    Some((at, velocity))
}

/// Paint the pool into `rect`. `law` is the Kala's law index; `presence` dims it all.
pub fn paint(painter: &Painter, rect: Rect, s: &KalaSnapshot, law: u8, presence: f32) {
    let span = rect.width().min(rect.height());
    let at = |p: [f32; 2]| rect.min + vec2(p[0], p[1]) * rect.size();
    let gold = |alpha: f32| GOLD.gamma_multiply((alpha * presence).clamp(0., 1.));
    match law {
        // Cycle: the tala as an orbit, sam a star at the top, khali an open gap below.
        0 => {
            let (center, radius) = (rect.center(), span * 0.4);
            let round = |turn: f32| {
                let angle = TAU * turn - FRAC_PI_2;
                center + radius * vec2(angle.cos(), angle.sin())
            };
            let orbit = (0..=96)
                .map(|i| round(0.54 + 0.92 * i as f32 / 96.))
                .collect();
            painter.add(Shape::line(orbit, Stroke::new(1., gold(0.22))));
            painter.circle_stroke(round(0.5), 3.5, Stroke::new(1., gold(0.28)));
            let (sam, flash) = (round(0.), s.sam_flash);
            painter.circle_filled(sam, 5. + 9. * flash, gold(0.10 + 0.30 * flash));
            star(
                painter,
                sam,
                3.5 + 2. * flash,
                BONE.gamma_multiply(presence),
            );
            painter.circle_filled(round(s.cycle_phase), 2., gold(0.75));
        }
        // Mycelium: filaments between neighbours, warming and bending as time slows.
        4 => {
            let warp = s.time_dilation.clamp(0., 1.);
            let warm = GOLD.lerp_to_gamma(SAFFRON, warp);
            for i in 0..NODES {
                for j in [(i + 1) % NODES, (i + 2) % NODES] {
                    let (a, b) = (at(s.nodes[i]), at(s.nodes[j]));
                    let bend = (b - a).rot90() * (0.18 * warp);
                    let curve = (0..=16)
                        .map(|k| {
                            let t = k as f32 / 16.;
                            a + (b - a) * t + bend * (4. * t * (1. - t))
                        })
                        .collect();
                    let alpha = (0.12 + 0.3 * warp) * presence;
                    painter.add(Shape::line(
                        curve,
                        Stroke::new(0.8, warm.gamma_multiply(alpha)),
                    ));
                }
            }
        }
        _ => {}
    }
    for ripple in s.ripples.iter().filter(|r| r.age < 1.) {
        let fade = (1. - ripple.age) * ripple.strength.clamp(0., 1.);
        let tone = GOLD.lerp_to_gamma(BONE, ripple.pitch_norm.clamp(0., 1.));
        let center = at([ripple.x, ripple.y]);
        for (ring, lag) in [(1., 0.), (0.6, 0.18)] {
            let age = (ripple.age - lag).max(0.);
            painter.circle_stroke(
                center,
                span * (0.04 + 0.42 * age),
                Stroke::new(
                    1.2 * ring,
                    tone.gamma_multiply(0.7 * ring * fade * presence),
                ),
            );
        }
    }
    for (node, glow) in s.nodes.iter().zip(s.node_glow) {
        let center = at(*node);
        let glow = glow.clamp(0., 1.);
        painter.circle_filled(center, 5. + 9. * glow, gold(0.06 + 0.28 * glow));
        painter.circle_filled(center, 2.4 + 1.6 * glow, gold(0.55 + 0.45 * glow));
    }
}

/// A small four-pointed star: a bright core and two crossed rays.
fn star(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    let stroke = Stroke::new(1.2, color);
    painter.line_segment(
        [center - vec2(radius, 0.), center + vec2(radius, 0.)],
        stroke,
    );
    painter.line_segment(
        [center - vec2(0., radius), center + vec2(0., radius)],
        stroke,
    );
    painter.circle_filled(center, radius * 0.4, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn xy_clamps_to_the_pool() {
        let pool = Rect::from_min_size(pos2(10., 20.), vec2(100., 50.));
        assert_eq!(xy(pool, pos2(60., 45.)), [0.5, 0.5]);
        assert_eq!(xy(pool, pos2(-5., 900.)), [0., 1.]);
    }

    #[test]
    fn a_resting_pool_has_six_nodes_inside_and_no_ripples() {
        let s = resting();
        assert!(s.nodes.iter().flatten().all(|v| (0.0..=1.0).contains(v)));
        assert!(s.ripples.iter().all(|r| r.age >= 1.));
    }
}

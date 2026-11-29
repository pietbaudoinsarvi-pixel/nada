//! Exact E8 root geometry and deterministic organic composition.
use std::{array, f64::consts::TAU, sync::OnceLock};

pub const ROOT_COUNT: usize = 240;
pub const NEIGHBOR_COUNT: usize = 56;
pub const AXIS_NAMES: [(&str, &str); 8] = [
    ("Struck", "Sung"),
    ("Drum", "Bell"),
    ("Sigh", "Flinch"),
    ("Touch", "Buzz"),
    ("Growl", "Bloom"),
    ("Swarm", "Choir"),
    ("Insect", "Leviathan"),
    ("Erode", "Heal"),
];
const FACE: [bool; 8] = [true, true, false, true, false, false, true, false];
type Coords = [i8; 8];

/// Stable ID. Dyads are ordered by axis pair, then (--, -+, +-, ++).
/// Spinors follow in ascending even-parity negative-axis mask order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RootId(u8);

impl RootId {
    pub const fn new(id: u8) -> Option<Self> {
        if (id as usize) < ROOT_COUNT {
            Some(Self(id))
        } else {
            None
        }
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    pub const fn coords_doubled(&self) -> Coords {
        ROOTS[self.index()]
    }

    pub fn coords_f32(&self) -> [f32; 8] {
        self.coords_doubled().map(|x| f32::from(x) * 0.5)
    }

    pub fn family(self) -> RootFamily {
        if self.index() >= 112 {
            return RootFamily::Spinor;
        }
        match self
            .coords_doubled()
            .iter()
            .zip(FACE)
            .filter(|&(x, face)| *x != 0 && face)
            .count()
        {
            2 => RootFamily::FaceDyad,
            1 => RootFamily::Crossing,
            _ => RootFamily::AnswerDyad,
        }
    }

    pub fn label(self) -> String {
        if self.family() == RootFamily::Spinor {
            return format!("Spinor Ecosystem #{}", self.index() - 111);
        }
        let coordinates = self.coords_doubled();
        let mut poles =
            AXIS_NAMES
                .iter()
                .zip(coordinates)
                .filter_map(|(&(minus, plus), x)| match x {
                    -2 => Some(minus),
                    2 => Some(plus),
                    _ => None,
                });
        format!("{} · {}", poles.next().unwrap(), poles.next().unwrap())
    }

    const fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootFamily {
    FaceDyad,
    AnswerDyad,
    Crossing,
    Spinor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum H4Shell {
    Speaking,
    Haunting,
}

pub fn roots() -> impl ExactSizeIterator<Item = RootId> {
    (0..ROOT_COUNT as u8).map(RootId)
}

const ROOTS: [Coords; ROOT_COUNT] = {
    let mut roots = [[0; 8]; ROOT_COUNT];
    let mut index = 0;
    let mut a = 0;
    while a < 8 {
        let mut b = a + 1;
        while b < 8 {
            let mut sign = 0;
            while sign < 4 {
                roots[index][a] = if sign & 2 == 0 { -2 } else { 2 };
                roots[index][b] = if sign & 1 == 0 { -2 } else { 2 };
                index += 1;
                sign += 1;
            }
            b += 1;
        }
        a += 1;
    }
    let mut mask = 0u16;
    while mask < 256 {
        if mask.count_ones().is_multiple_of(2) {
            let mut axis = 0;
            while axis < 8 {
                roots[index][axis] = if mask & (1 << axis) == 0 { 1 } else { -1 };
                axis += 1;
            }
            index += 1;
        }
        mask += 1;
    }
    roots
};

// Invert the canonical enumeration. Callers supply coordinates already in E8.
fn identify(coords: Coords) -> RootId {
    if coords[0].abs() == 1 {
        let mask = coords
            .iter()
            .enumerate()
            .fold(0, |bits, (axis, &x)| bits | (u8::from(x < 0) << axis));
        return RootId(112 + mask / 2);
    }
    let mut axes = coords.iter().enumerate().filter(|&(_, &x)| x != 0);
    let (a, x) = axes.next().unwrap();
    let (b, y) = axes.next().unwrap();
    let pair = a * (15 - a) / 2 + b - a - 1;
    RootId(4 * pair as u8 + 2 * u8::from(*x > 0) + u8::from(*y > 0))
}

fn inner(a: Coords, b: Coords) -> i8 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum::<i8>() / 4
}

pub fn dot(a: RootId, b: RootId) -> i8 {
    inner(a.coords_doubled(), b.coords_doubled())
}

pub fn neighbors(root: RootId) -> &'static [RootId; NEIGHBOR_COUNT] {
    static NEIGHBORS: OnceLock<[[RootId; NEIGHBOR_COUNT]; ROOT_COUNT]> = OnceLock::new();
    &NEIGHBORS.get_or_init(|| {
        array::from_fn(|i| {
            let mut adjacent = roots().filter(|&r| dot(RootId(i as u8), r) == 1);
            array::from_fn(|_| adjacent.next().unwrap())
        })
    })[root.index()]
}

pub fn antipode(root: RootId) -> RootId {
    identify(root.coords_doubled().map(|x| -x))
}

pub fn cadence_resolve(a: RootId, b: RootId) -> Option<RootId> {
    (dot(a, b) == -1).then(|| {
        let (a, b) = (a.coords_doubled(), b.coords_doubled());
        identify(array::from_fn(|i| a[i] + b[i]))
    })
}

pub fn cadence_pairs(target: RootId) -> [(RootId, RootId); 28] {
    let target_coords = target.coords_doubled();
    let mut pairs = neighbors(target).iter().filter_map(|&a| {
        let a_coords = a.coords_doubled();
        let b = identify(array::from_fn(|i| target_coords[i] - a_coords[i]));
        (a < b).then_some((a, b))
    });
    array::from_fn(|_| pairs.next().unwrap())
}

pub fn deceptive_neighbors(target: RootId) -> Vec<RootId> {
    neighbors(target).to_vec()
}

fn reflect_coords(root: Coords, mirror: Coords) -> Coords {
    let product = inner(root, mirror);
    array::from_fn(|i| root[i] - product * mirror[i])
}

pub fn reflect(root: RootId, mirror: RootId) -> RootId {
    identify(reflect_coords(
        root.coords_doubled(),
        mirror.coords_doubled(),
    ))
}

const SIMPLE_ROOTS: [Coords; 8] = [
    [1, -1, -1, -1, -1, -1, -1, 1],
    [2, 2, 0, 0, 0, 0, 0, 0],
    [-2, 2, 0, 0, 0, 0, 0, 0],
    [0, -2, 2, 0, 0, 0, 0, 0],
    [0, 0, -2, 2, 0, 0, 0, 0],
    [0, 0, 0, -2, 2, 0, 0, 0],
    [0, 0, 0, 0, -2, 2, 0, 0],
    [0, 0, 0, 0, 0, -2, 2, 0],
];
const CLOCK_ORDER: [usize; 8] = [1, 4, 6, 8, 2, 3, 5, 7];

struct Clock {
    next: [RootId; ROOT_COUNT],
    ring_step: [(u8, u8); ROOT_COUNT],
    xy: [[f32; 2]; ROOT_COUNT],
    shells: [H4Shell; ROOT_COUNT],
}

fn clock() -> &'static Clock {
    static CLOCK: OnceLock<Clock> = OnceLock::new();
    CLOCK.get_or_init(|| {
        let next = array::from_fn(|i| {
            let coords = CLOCK_ORDER.iter().fold(ROOTS[i], |r, &axis| {
                reflect_coords(r, SIMPLE_ROOTS[axis - 1])
            });
            identify(coords)
        });
        // The first Fourier mode of the Coxeter action projects onto its plane.
        let mut anchor = RootId(0);
        let basis: [(RootId, f64, f64); 30] = array::from_fn(|step| {
            let (sin, cos) = (step as f64 * TAU / 30.0).sin_cos();
            let row = (anchor, cos, sin);
            anchor = next[anchor.index()];
            row
        });
        let plane: [[f64; 2]; ROOT_COUNT] = array::from_fn(|i| {
            basis.iter().fold([0.0; 2], |[x, y], &(anchor, cos, sin)| {
                let weight = f64::from(dot(RootId(i as u8), anchor));
                [x + weight * cos, y + weight * sin]
            })
        });
        let radius = |r: RootId| {
            let [x, y] = plane[r.index()];
            x.hypot(y)
        };
        let mut seen = [false; ROOT_COUNT];
        let mut starts = [RootId(0); 8];
        let mut orbit_count = 0;
        for root in roots() {
            if seen[root.index()] {
                continue;
            }
            starts[orbit_count] = root;
            orbit_count += 1;
            let mut r = root;
            for _ in 0..30 {
                seen[r.index()] = true;
                r = next[r.index()];
            }
        }
        starts.sort_unstable_by(|&a, &b| radius(a).total_cmp(&radius(b)));
        let outer_radius = radius(starts[7]);
        let mut ring_step = [(0, 0); ROOT_COUNT];
        for (ring, &start) in starts.iter().enumerate() {
            let mut root = start;
            for step in 0..30 {
                ring_step[root.index()] = (ring as u8, step);
                root = next[root.index()];
            }
        }
        let shells = array::from_fn(|i| {
            let root = RootId(i as u8);
            let ahead = |steps| (0..steps).fold(root, |r, _| next[r.index()]);
            // Sign of r·T(r), with T = I + 2(c^6 + c^-6), stays integral.
            if 2 + 2 * (dot(root, ahead(6)) + dot(root, ahead(24))) > 0 {
                H4Shell::Speaking
            } else {
                H4Shell::Haunting
            }
        });
        Clock {
            next,
            ring_step,
            xy: plane.map(|xy| xy.map(|v| (v / outer_radius) as f32)),
            shells,
        }
    })
}

pub fn coxeter_next(root: RootId) -> RootId {
    clock().next[root.index()]
}

/// Ring 0 is innermost. Step 0 is the lowest ID in that orbit.
pub fn coxeter_ring(root: RootId) -> (u8, u8) {
    clock().ring_step[root.index()]
}

/// Coxeter-plane projection with outer radius normalized to one.
pub fn coxeter_xy(root: RootId) -> [f32; 2] {
    clock().xy[root.index()]
}

pub fn h4_shell(root: RootId) -> H4Shell {
    clock().shells[root.index()]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuasiEvent {
    pub onset_beats: f64,
    pub root: RootId,
}

/// Slice the E8 lattice along the rank-two module spanned by the seed and T(seed).
/// On the two H4 projections those generators have scalar coordinates (1, 1)
/// and (sqrt(5), -sqrt(5)). The acceptance strip has width 1 + sqrt(5).
/// `window` slides the cut by that fraction of its width, changing the phrase
/// phase while preserving the two exact gap lengths.
pub fn quasicrystal_walk(seed: RootId, steps: usize, window: f64) -> Vec<QuasiEvent> {
    let long = 5.0_f64.sqrt();
    let width = 1.0 + long;
    let position = if window.is_finite() {
        window.rem_euclid(1.0)
    } else {
        0.0
    };
    let offset = (position + f64::from(seed.get()) / ROOT_COUNT as f64).fract() * width;
    let (mut short_count, mut long_count) = (0, 0);
    let mut root = seed;
    let mut result = Vec::with_capacity(steps);
    for _ in 0..steps {
        result.push(QuasiEvent {
            onset_beats: short_count as f64 + long_count as f64 * long,
            root,
        });
        let internal = offset + short_count as f64 - long_count as f64 * long;
        let shell = if internal < long {
            short_count += 1;
            H4Shell::Speaking
        } else {
            long_count += 1;
            H4Shell::Haunting
        };
        let slot = (internal / width * NEIGHBOR_COUNT as f64) as usize % NEIGHBOR_COUNT;
        let adjacent = neighbors(root);
        root = (0..NEIGHBOR_COUNT)
            .map(|i| adjacent[(slot + i) % NEIGHBOR_COUNT])
            .find(|&candidate| h4_shell(candidate) == shell)
            .unwrap_or(adjacent[slot]);
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrownNote {
    pub onset_beats: f64,
    pub pitch: u8,
    pub length_beats: f64,
    pub velocity: f64,
}

/// Turtle grammar: F becomes F [+F] F, with occasional [-F] forks.
/// Branches inherit their parent's timing and intensity before turning outward.
/// The rewrite budget is seven generations, independent of the seed length.
pub fn lsystem_grow(seed_pitches: &[u8], generations: usize, branch_bias: f64) -> Vec<GrownNote> {
    let bias = if branch_bias.is_finite() {
        branch_bias.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let generations = generations.min(7);
    let mut notes: Vec<_> = seed_pitches
        .iter()
        .enumerate()
        .map(|(i, &pitch)| GrownNote {
            onset_beats: i as f64,
            pitch: pitch.min(127),
            length_beats: 0.82,
            velocity: 0.82,
        })
        .collect();
    for generation in 0..generations {
        let mut grown = Vec::with_capacity(notes.len() * 3);
        for (index, note) in notes.into_iter().enumerate() {
            let span = note.length_beats;
            let turn = hash((index as u32).wrapping_add((generation as u32) << 24));
            let upward = f64::from(turn) / f64::from(u32::MAX) < bias;
            let interval = if upward {
                5i16 + (turn % 3) as i16
            } else {
                -3 - (turn % 3) as i16
            };
            grown.push(GrownNote {
                length_beats: span * 0.55,
                ..note
            });
            grown.push(GrownNote {
                onset_beats: note.onset_beats + span * 0.31,
                pitch: (i16::from(note.pitch) + interval).clamp(0, 127) as u8,
                length_beats: span * 0.39,
                velocity: note.velocity * 0.82,
            });
            grown.push(GrownNote {
                onset_beats: note.onset_beats + span * 0.6,
                pitch: (i16::from(note.pitch) - interval.signum() * 2).clamp(0, 127) as u8,
                length_beats: span * 0.4,
                velocity: note.velocity * 0.91,
            });
            if turn.is_multiple_of(7) {
                grown.push(GrownNote {
                    onset_beats: note.onset_beats + span * 0.46,
                    pitch: (i16::from(note.pitch) - interval).clamp(0, 127) as u8,
                    length_beats: span * 0.34,
                    velocity: note.velocity * 0.68,
                });
            }
        }
        notes = grown;
    }
    notes.sort_by(|a, b| a.onset_beats.total_cmp(&b.onset_beats));
    notes
}

fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

fn strength(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Conductive undirected trails and two competing populations on the root graph.
pub struct RootEcosystem {
    trails: [[f32; NEIGHBOR_COUNT]; ROOT_COUNT],
    prey: [f32; ROOT_COUNT],
    predator: [f32; ROOT_COUNT],
}

impl Default for RootEcosystem {
    fn default() -> Self {
        Self {
            trails: [[0.05; NEIGHBOR_COUNT]; ROOT_COUNT],
            prey: [0.0; ROOT_COUNT],
            predator: [0.0; ROOT_COUNT],
        }
    }
}

impl RootEcosystem {
    /// Supply populations for a species. Values are normalized densities.
    pub fn seed(&mut self, root: RootId, prey: f32, predator: f32) {
        self.prey[root.index()] = strength(prey);
        self.predator[root.index()] = strength(predator);
    }

    pub fn populations(&self, root: RootId) -> (f32, f32) {
        (self.prey[root.index()], self.predator[root.index()])
    }

    pub fn conductivity(&self, from: RootId, to: RootId) -> Option<f32> {
        let edge = neighbors(from).binary_search(&to).ok()?;
        Some(self.trails[from.index()][edge])
    }

    /// A visit increases flow along an existing edge, feeding habitats at its ends.
    pub fn visit(&mut self, from: RootId, to: RootId, flow: f32) -> bool {
        let Ok(edge) = neighbors(from).binary_search(&to) else {
            return false;
        };
        let reverse = neighbors(to).binary_search(&from).unwrap();
        let flow = strength(flow);
        let trail = self.trails[from.index()][edge];
        let trail = trail + (1.0 - trail) * flow * 0.35;
        self.trails[from.index()][edge] = trail;
        self.trails[to.index()][reverse] = trail;
        self.prey[to.index()] += (1.0 - self.prey[to.index()]) * flow * 0.12;
        self.predator[from.index()] += (1.0 - self.predator[from.index()]) * flow * 0.04;
        true
    }

    pub fn preferred_neighbor(&self, root: RootId) -> RootId {
        let mut best = 0;
        for i in 1..NEIGHBOR_COUNT {
            if self.trails[root.index()][i] > self.trails[root.index()][best] {
                best = i;
            }
        }
        neighbors(root)[best]
    }

    /// One slow evolution tick (up to a quarter second). Unused trails relax
    /// to baseline. Population interactions use the same pre-tick state.
    pub fn step(&mut self, seconds: f32) {
        let dt = strength(seconds).min(0.25);
        let mut prey = self.prey;
        let mut predator = self.predator;
        for root in roots() {
            let i = root.index();
            let (mut food, mut threat) = (0.0, 0.0);
            for (&other, trail) in neighbors(root).iter().zip(&mut self.trails[i]) {
                let j = other.index();
                food += self.prey[j] * *trail;
                threat += self.predator[j] * *trail;
                *trail += (0.05 - *trail) * dt * 0.22;
            }
            // Lotka–Volterra cross terms, with finite carrying capacity.
            prey[i] =
                strength(prey[i] + dt * prey[i] * (0.48 - 0.40 * prey[i] - 1.6 * threat.min(1.0)));
            predator[i] = strength(
                predator[i] + dt * predator[i] * (1.35 * food.min(1.0) - 0.18 - 0.36 * predator[i]),
            );
        }
        self.prey = prey;
        self.predator = predator;
    }
}

/// A fixed-weight neural cellular automaton with a conditioned home pattern.
/// Each cell updates simultaneously from its state and its 56-neighbor message.
pub struct E8NcaField {
    target: RootId,
    cells: [f32; ROOT_COUNT],
    home: [f32; ROOT_COUNT],
    tick: u32,
}

impl E8NcaField {
    pub fn new(target: RootId) -> Self {
        let home = Self::pattern(target);
        Self {
            target,
            cells: home,
            home,
            tick: 0,
        }
    }

    fn pattern(target: RootId) -> [f32; ROOT_COUNT] {
        array::from_fn(|i| match dot(target, RootId(i as u8)) {
            2 => 1.0,
            1 => 0.35,
            _ => 0.0,
        })
    }

    pub fn target(&self) -> RootId {
        self.target
    }

    pub fn set_target(&mut self, target: RootId) {
        self.target = target;
        self.home = Self::pattern(target);
    }

    pub fn cells(&self) -> &[f32; ROOT_COUNT] {
        &self.cells
    }

    pub fn perturb(&mut self, root: RootId, activity: f32) {
        self.cells[root.index()] = strength(activity);
    }

    pub fn step(&mut self, healing: f32, mutation: f32) {
        let healing = strength(healing);
        let mutation = strength(mutation);
        let tick = self.tick;
        self.tick = self.tick.wrapping_add(1);
        self.cells = array::from_fn(|i| {
            let (activity, residual) =
                neighbors(RootId(i as u8))
                    .iter()
                    .fold((0.0, 0.0), |(activity, residual), &r| {
                        let j = r.index();
                        (
                            activity + self.cells[j],
                            residual + self.cells[j] - self.home[j],
                        )
                    });
            let here = self.cells[i];
            let residual = residual / NEIGHBOR_COUNT as f32;
            let repair = (self.home[i] - here + 0.25 * residual).clamp(-0.5, 0.5);
            let noise =
                (hash(tick.wrapping_mul(240).wrapping_add(i as u32)) >> 8) as f32 / 16_777_216.0;
            let excitation =
                (activity / NEIGHBOR_COUNT as f32 * 2.5 + noise * 0.16 - 0.12).clamp(0.0, 1.0);
            let growth = excitation * excitation * (3.0 - 2.0 * excitation) - here;
            strength(here + 0.28 * healing * repair + 0.16 * mutation * growth)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_root_system_and_clock() {
        let mut shells = [[0; 4]; 2];
        let mut ring_sizes = [0; 8];
        let mut ring_radii = [0.0f32; 8];
        let mut clock_moves = [0; 5];
        for r in roots() {
            assert_eq!(identify(r.coords_doubled()), r);
            assert_eq!(r.coords_doubled().iter().map(|x| x * x).sum::<i8>(), 8);
            assert_eq!(dot(r, antipode(r)), -2);
            let mut products = [0; 5];
            for s in roots() {
                products[(dot(r, s) + 2) as usize] += 1;
                let reflected = reflect(r, s);
                assert_eq!(dot(reflected, s), -dot(r, s));
                assert_eq!(reflect(reflected, s), r);
            }
            assert_eq!(products, [1, 56, 126, 56, 1]);
            assert!(neighbors(r).windows(2).all(|pair| pair[0] < pair[1]));
            assert!(neighbors(r).iter().all(|&s| dot(r, s) == 1));
            let pairs = cadence_pairs(r);
            let mut partners: Vec<_> = pairs.iter().flat_map(|&(a, b)| [a, b]).collect();
            partners.sort_unstable();
            assert_eq!(&partners[..], neighbors(r));
            for (a, b) in pairs {
                assert_eq!(cadence_resolve(a, b), Some(r));
            }
            let next = coxeter_next(r);
            clock_moves[(dot(r, next) + 2) as usize] += 1;
            let (ring, step) = coxeter_ring(r);
            let ring = usize::from(ring);
            ring_sizes[ring] += 1;
            assert_eq!(coxeter_ring(next), (ring as u8, (step + 1) % 30));
            let half = (0..15).fold(r, |s, _| coxeter_next(s));
            assert_eq!(half, antipode(r));
            let [x, y] = coxeter_xy(r);
            let [nx, ny] = coxeter_xy(next);
            let (sin, cos) = (std::f32::consts::TAU / 30.0).sin_cos();
            assert!((nx - (x * cos - y * sin)).abs() < 1e-6);
            assert!((ny - (x * sin + y * cos)).abs() < 1e-6);
            let radius = x.hypot(y);
            if step == 0 {
                ring_radii[ring] = radius;
            }
            let shell = usize::from(h4_shell(r) == H4Shell::Haunting);
            shells[shell][r.family() as usize] += 1;
        }
        assert_eq!(shells, [[6, 18, 32, 64], [18, 6, 32, 64]]);
        assert_eq!(ring_sizes, [30; 8]);
        assert_eq!(clock_moves, [0, 90, 120, 30, 0]);
        assert!(ring_radii[0] > 0.0 && ring_radii.windows(2).all(|p| p[0] < p[1]));
        assert_eq!(RootId(3).label(), "Sung · Bell");
        assert!(RootId::new(240).is_none());
    }

    #[test]
    fn quasicrystal_is_aperiodic_with_exact_gaps_and_neighbors() {
        let walk = quasicrystal_walk(RootId(5), 2048, 0.2);
        assert_eq!(walk, quasicrystal_walk(RootId(5), 2048, 0.2));
        assert_ne!(walk, quasicrystal_walk(RootId(5), 2048, 0.4));
        let gaps: Vec<_> = walk
            .windows(2)
            .map(|w| {
                assert_eq!(dot(w[0].root, w[1].root), 1);
                let gap = w[1].onset_beats - w[0].onset_beats;
                assert!((gap - 1.0).abs() < 1e-10 || (gap - 5.0_f64.sqrt()).abs() < 1e-10);
                gap > 2.0
            })
            .collect();
        for period in 1..256 {
            assert_ne!(gaps[..gaps.len() - period], gaps[period..]);
        }
    }

    #[test]
    fn grammar_grows_deterministically_with_biased_branches() {
        let seed = [0, 60, 127];
        let plain = lsystem_grow(&seed, 0, 0.5);
        let grown = lsystem_grow(&seed, 3, 0.7);
        assert_eq!(plain.iter().map(|n| n.pitch).collect::<Vec<_>>(), seed);
        assert!(grown.len() >= plain.len() * 27);
        assert!(
            grown
                .iter()
                .all(|n| n.pitch <= 127 && n.velocity > 0.0 && n.length_beats > 0.0)
        );
        assert!(
            grown
                .windows(2)
                .all(|w| w[0].onset_beats <= w[1].onset_beats)
        );
        assert_eq!(grown, lsystem_grow(&seed, 3, 0.7));
        assert_ne!(lsystem_grow(&seed, 3, 0.0), lsystem_grow(&seed, 3, 1.0));
    }

    #[test]
    fn trails_reinforce_evaporate_and_link_competing_populations() {
        let mut world = RootEcosystem::default();
        let a = RootId(0);
        let b = neighbors(a)[30];
        let isolated = antipode(a);
        assert!(!world.visit(a, isolated, 1.0));
        for _ in 0..12 {
            assert!(world.visit(a, b, 1.0));
        }
        let trail = world.conductivity(a, b).unwrap();
        assert_eq!(world.conductivity(b, a), Some(trail));
        assert_eq!(world.preferred_neighbor(a), b);
        world.seed(a, 0.0, 0.25);
        world.seed(b, 0.8, 0.0);
        world.seed(isolated, 0.0, 0.25);
        for _ in 0..4 {
            world.step(0.25);
        }
        assert!(world.populations(a).1 > 0.25);
        assert!(world.populations(isolated).1 < 0.25);
        assert!(world.populations(b).0 < 0.8);
        assert!(world.conductivity(a, b).unwrap() < trail);
    }

    #[test]
    fn cellular_field_repairs_and_mutates_across_edges() {
        let target = RootId(113);
        let mut field = E8NcaField::new(target);
        let home = *field.cells();
        for r in roots().step_by(3) {
            field.perturb(r, 0.85);
        }
        field.perturb(target, 0.0);
        for _ in 0..150 {
            field.step(1.0, 0.0);
        }
        assert!(
            field
                .cells()
                .iter()
                .zip(home)
                .all(|(a, b)| (a - b).abs() < 1e-5)
        );
        for _ in 0..4 {
            field.step(0.0, 1.0);
        }
        assert_ne!(*field.cells(), home);
        let other = RootId(0);
        field.set_target(other);
        for _ in 0..150 {
            field.step(1.0, 0.0);
        }
        assert!((field.cells()[other.index()] - 1.0).abs() < 1e-5);
    }
}

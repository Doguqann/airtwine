//! Paper in front of the camera: where it is in the picture, making it look clean, and the PDF.

use std::{f32::consts::TAU, io::Write};

/// The corners of a sheet as parts of the width and height: top left, top right, bottom right,
/// bottom left.
pub type Corners = [(f32, f32); 4];

/// The search happens in a picture of about this many pixels on its longer side.
const SMALL: usize = 240;
/// Directions that a line can have. Each says on which side of it the bright paper is.
const ANGLES: usize = 180;
/// Lines looked at for each side of the sheet.
const PER_SIDE: usize = 7;
/// How much brighter paper must be than what is around it.
const EDGE: f32 = 14.0;
/// Enough for white paper on a white table, where only a faint shadow shows its edge.
const FAINT: f32 = 4.0;

/// What `find_paper` found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub corners: Corners,
    /// Clear edges all around, so that nobody has to check.
    pub sure: bool,
}

struct Grey {
    width: usize,
    height: usize,
    pixels: Vec<f32>,
}

impl Grey {
    /// Averages blocks of pixels, which also takes care of the noise.
    fn shrink(pixels: &[u8], width: usize, height: usize, stride: usize) -> Option<Self> {
        if width < 32 || height < 32 || stride < width {
            return None;
        }
        // The last line may be shorter than the others.
        if pixels.len() < stride.checked_mul(height - 1)?.checked_add(width)? {
            return None;
        }
        let block = (width.max(height) / SMALL).max(1);
        let (w, h) = (width / block, height / block);
        let mut small = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let sum: u32 = (0..block)
                    .map(|dy| {
                        let from = (y * block + dy) * stride + x * block;
                        pixels[from..from + block]
                            .iter()
                            .map(|p| u32::from(*p))
                            .sum::<u32>()
                    })
                    .sum();
                small.push(sum as f32 / (block * block) as f32);
            }
        }
        Some(
            Self {
                width: w,
                height: h,
                pixels: small,
            }
            .blurred(),
        )
    }

    fn at(&self, x: usize, y: usize) -> f32 {
        self.pixels[y * self.width + x]
    }

    fn blurred(&self) -> Self {
        let mut pixels = Vec::with_capacity(self.pixels.len());
        for y in 0..self.height {
            for x in 0..self.width {
                let (mut sum, mut count) = (0.0, 0.0);
                for near_y in y.saturating_sub(1)..(y + 2).min(self.height) {
                    for near_x in x.saturating_sub(1)..(x + 2).min(self.width) {
                        sum += self.at(near_x, near_y);
                        count += 1.0;
                    }
                }
                pixels.push(sum / count);
            }
        }
        Self {
            width: self.width,
            height: self.height,
            pixels,
        }
    }
}

/// All points with `x * cos + y * sin == distance`. The paper is where the sum is larger.
#[derive(Clone, Copy)]
struct Line {
    cos: f32,
    sin: f32,
    distance: f32,
}

impl Line {
    fn cross(&self, other: &Self) -> Option<(f32, f32)> {
        let det = self.cos * other.sin - self.sin * other.cos;
        (det.abs() > 0.3).then(|| {
            (
                (self.distance * other.sin - other.distance * self.sin) / det,
                (self.cos * other.distance - other.cos * self.distance) / det,
            )
        })
    }
}

/// Where the picture gets brighter, and in which direction.
struct Edges {
    width: usize,
    height: usize,
    edge: f32,
    /// Strength and direction as an index into the angles. No strength where there is no edge.
    points: Vec<(f32, u16)>,
}

impl Edges {
    /// With `dark`, what is looked for is darker than what is around it.
    fn new(grey: &Grey, edge: f32, dark: bool) -> Self {
        let (width, height) = (grey.width, grey.height);
        let mut slopes = vec![(0.0f32, 0.0f32, 0.0f32); width * height];
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                let right = grey.at(x + 1, y - 1) + 2.0 * grey.at(x + 1, y) + grey.at(x + 1, y + 1);
                let left = grey.at(x - 1, y - 1) + 2.0 * grey.at(x - 1, y) + grey.at(x - 1, y + 1);
                let below = grey.at(x - 1, y + 1) + 2.0 * grey.at(x, y + 1) + grey.at(x + 1, y + 1);
                let above = grey.at(x - 1, y - 1) + 2.0 * grey.at(x, y - 1) + grey.at(x + 1, y - 1);
                let sign = if dark { -0.25 } else { 0.25 };
                let (dx, dy) = ((right - left) * sign, (below - above) * sign);
                slopes[y * width + x] = (dx, dy, dx.hypot(dy));
            }
        }
        let mut points = vec![(0.0, 0); width * height];
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                let (dx, dy, strength) = slopes[y * width + x];
                if strength < edge / 2.0 {
                    continue;
                }
                // Only the ridge counts, so that each edge is one pixel wide.
                let step_x = (dx / strength).round() as isize;
                let step_y = (dy / strength).round() as isize;
                let next = |sign: isize| {
                    let x = x.wrapping_add_signed(sign * step_x);
                    let y = y.wrapping_add_signed(sign * step_y);
                    slopes[y * width + x].2
                };
                if strength >= next(1) && strength > next(-1) {
                    let angle = dy.atan2(dx).rem_euclid(TAU) / TAU * ANGLES as f32;
                    points[y * width + x] = (strength, angle as u16 % ANGLES as u16);
                }
            }
        }
        Self {
            width,
            height,
            edge,
            points,
        }
    }

    /// The strongest lines whose paper lies in about the direction of `side`, in quarter turns.
    fn lines(&self, side: usize) -> Vec<Line> {
        let reach = self.width.hypot_len(self.height);
        let rows = 2 * reach + 1;
        let spread = ANGLES / 8;
        let first = side * ANGLES / 4 + ANGLES - spread;
        let count = 2 * spread + 1;
        let directions: Vec<(f32, f32)> = (0..count)
            .map(|turn| {
                let (sin, cos) = (((first + turn) % ANGLES) as f32 * TAU / ANGLES as f32).sin_cos();
                (cos, sin)
            })
            .collect();
        let mut votes = vec![0.0f32; count * rows];
        for y in 0..self.height {
            for x in 0..self.width {
                let (strength, angle) = self.points[y * self.width + x];
                if strength == 0.0 {
                    continue;
                }
                let turn = (usize::from(angle) + 2 * ANGLES - first) % ANGLES;
                if turn >= count {
                    continue;
                }
                // A faint edge counts less, but a strong one must not win by strength alone.
                let vote = (strength / self.edge).min(1.5);
                for turn in turn.saturating_sub(4)..(turn + 5).min(count) {
                    let (cos, sin) = directions[turn];
                    let distance = (x as f32 * cos + y as f32 * sin).round() as isize;
                    votes[turn * rows + distance.wrapping_add_unsigned(reach) as usize] += vote;
                }
            }
        }
        let least = self.width.min(self.height) as f32 * 0.18;
        let mut found = Vec::new();
        while found.len() < PER_SIDE {
            let (best, most) = votes
                .iter()
                .enumerate()
                .fold(
                    (0, 0.0),
                    |best, (index, vote)| if *vote > best.1 { (index, *vote) } else { best },
                );
            if most < least {
                break;
            }
            let (turn, row) = (best / rows, best % rows);
            let (cos, sin) = directions[turn];
            found.push(Line {
                cos,
                sin,
                distance: row as f32 - reach as f32,
            });
            for turn in turn.saturating_sub(4)..(turn + 5).min(count) {
                for row in row.saturating_sub(4)..(row + 5).min(rows) {
                    votes[turn * rows + row] = 0.0;
                }
            }
        }
        found
    }

    /// The part of the way between two corners that has an edge with the paper on the right side.
    fn support(&self, from: (f32, f32), to: (f32, f32), line: &Line) -> f32 {
        let steps = ((to.0 - from.0).hypot(to.1 - from.1) as usize / 2).max(1);
        let (mut hits, mut seen) = (0, 0);
        for step in 0..=steps {
            let part = step as f32 / steps as f32;
            let x = from.0 + (to.0 - from.0) * part;
            let y = from.1 + (to.1 - from.1) * part;
            if x < 3.0 || y < 3.0 || x >= self.width as f32 - 3.0 || y >= self.height as f32 - 3.0 {
                continue;
            }
            seen += 1;
            hits += usize::from((-2..=2).any(|off| {
                let x = (x + line.cos * off as f32).round() as usize;
                let y = (y + line.sin * off as f32).round() as usize;
                let (strength, angle) = self.points[y * self.width + x];
                let angle = f32::from(angle) * TAU / ANGLES as f32;
                strength > 0.0 && angle.cos() * line.cos + angle.sin() * line.sin > 0.8
            }));
        }
        if seen * 2 < steps {
            0.0
        } else {
            hits as f32 / seen as f32
        }
    }
}

trait Diagonal {
    fn hypot_len(self, other: Self) -> usize;
}

impl Diagonal for usize {
    fn hypot_len(self, other: Self) -> usize {
        (self as f32).hypot(other as f32).ceil() as usize + 1
    }
}

/// Looks for a sheet: a bright one on something darker first, then with less to go by. `stride` is
/// the length of a line in `pixels`.
pub fn find_paper(pixels: &[u8], width: usize, height: usize, stride: usize) -> Option<Found> {
    let grey = Grey::shrink(pixels, width, height, stride)?;
    let clear = search(&grey, EDGE, false, false);
    let sure = clear.is_some();
    let quad = clear
        .or_else(|| search(&grey, FAINT, false, true))
        .or_else(|| search(&grey, FAINT, true, true))?;
    let block = (width.max(height) / SMALL).max(1) as f32;
    let quad = quad.map(|(x, y)| ((x + 0.5) * block, (y + 0.5) * block));
    let sharp = Sharp {
        pixels,
        width,
        height,
        stride,
    };
    let quad = if sure {
        sharp.refine(&quad).unwrap_or(quad)
    } else {
        quad
    };
    let (w, h) = (width as f32, height as f32);
    let corners = quad.map(|(x, y)| ((x / w).clamp(0.0, 1.0), (y / h).clamp(0.0, 1.0)));
    Some(Found { corners, sure })
}

impl Grey {
    /// Whether the paper ends here. Beyond a line that is only printed on it, there is more paper.
    fn ends(&self, from: (f32, f32), to: (f32, f32), line: &Line, least: f32, dark: bool) -> bool {
        // As bright as the brighter parts, because text and drawings do not count.
        let light = |side: f32| {
            let mut seen = Vec::new();
            for step in 4..=60 {
                let part = step as f32 / 64.0;
                for off in [4.0, 6.0, 8.0, 10.0] {
                    let x = from.0 + (to.0 - from.0) * part + line.cos * off * side;
                    let y = from.1 + (to.1 - from.1) * part + line.sin * off * side;
                    if x >= 0.0 && y >= 0.0 && x < self.width as f32 && y < self.height as f32 {
                        seen.push(self.at(x as usize, y as usize));
                    }
                }
            }
            seen.sort_by(f32::total_cmp);
            (seen.len() >= 20).then(|| seen[seen.len() * 7 / 10])
        };
        let Some((paper, table)) = light(1.0).zip(light(-1.0)) else {
            return true;
        };
        if dark {
            table - paper > least
        } else {
            paper - table > least
        }
    }
}

/// With `cut`, one side of the sheet may lie outside of the picture.
fn search(grey: &Grey, edge: f32, dark: bool, cut: bool) -> Option<[(f32, f32); 4]> {
    let edges = Edges::new(grey, edge, dark);
    let (w, h) = (grey.width as f32, grey.height as f32);
    let ends = [
        (1.0, 0.0, 0.0),
        (0.0, 1.0, 0.0),
        (-1.0, 0.0, 1.0 - w),
        (0.0, -1.0, 1.0 - h),
    ];
    // The paper is to the right of its left side, below its top, and so on. The end of the picture
    // is no real side.
    let [lefts, tops, rights, bottoms] = [0, 1, 2, 3].map(|side| {
        let mut lines: Vec<(Line, bool)> = edges
            .lines(side)
            .into_iter()
            .map(|line| (line, true))
            .collect();
        if cut {
            let (cos, sin, distance) = ends[side];
            lines.push((Line { cos, sin, distance }, false));
        }
        lines
    });
    let least_area = if cut { 0.3 } else { 0.12 };
    let inside =
        |(x, y): &(f32, f32)| *x > -0.03 * w && *x < 1.03 * w && *y > -0.03 * h && *y < 1.03 * h;
    let mut best: Option<(f32, [(f32, f32); 4])> = None;
    for left in &lefts {
        for top in &tops {
            let Some(top_left) = left.0.cross(&top.0).filter(inside) else {
                continue;
            };
            for right in &rights {
                let Some(top_right) = right.0.cross(&top.0).filter(inside) else {
                    continue;
                };
                for bottom in &bottoms {
                    let sides = [top, right, bottom, left];
                    if sides.iter().filter(|side| !side.1).count() > 1 {
                        continue;
                    }
                    let Some(low_right) = right.0.cross(&bottom.0).filter(inside) else {
                        continue;
                    };
                    let Some(low_left) = left.0.cross(&bottom.0).filter(inside) else {
                        continue;
                    };
                    let quad = [top_left, top_right, low_right, low_left];
                    // Around something dark, all sides change places.
                    if top_right.0 <= top_left.0 || low_left.1 <= top_left.1 {
                        continue;
                    }
                    let area = area(&quad) / (w * h);
                    if area < least_area || !is_sheet(&quad) {
                        continue;
                    }
                    let mut support = 0.0;
                    let good = sides.iter().enumerate().all(|(at, (line, real))| {
                        let next = quad[(at + 1) % 4];
                        let part = if *real {
                            edges.support(quad[at], next, line)
                        } else {
                            0.45
                        };
                        support += part / 4.0;
                        part >= 0.45
                    });
                    let score = support * area.powf(0.35);
                    let ends = |at: usize| {
                        let (line, real) = sides[at];
                        !real || grey.ends(quad[at], quad[(at + 1) % 4], line, edge / 2.0, dark)
                    };
                    let better = best.is_none_or(|(most, _)| score > most);
                    if good && better && (0..4).all(ends) {
                        best = Some((score, quad));
                    }
                }
            }
        }
    }
    best.map(|(_, quad)| quad)
}

/// The picture as it came, to find out where exactly the edges are.
struct Sharp<'a> {
    pixels: &'a [u8],
    width: usize,
    height: usize,
    stride: usize,
}

impl Sharp<'_> {
    fn at(&self, x: f32, y: f32) -> Option<f32> {
        let inside = x >= 0.0 && y >= 0.0 && x < self.width as f32 && y < self.height as f32;
        inside.then(|| f32::from(self.pixels[y as usize * self.stride + x as usize]))
    }

    /// Moves each side to where the picture really gets brighter close by.
    fn refine(&self, quad: &[(f32, f32); 4]) -> Option<[(f32, f32); 4]> {
        let sides = [0, 1, 2, 3].map(|at| self.side(quad[at], quad[(at + 1) % 4]));
        let mut corners = *quad;
        for (at, corner) in corners.iter_mut().enumerate() {
            *corner = sides[(at + 3) % 4].cross(&sides[at])?;
        }
        is_sheet(&corners).then_some(corners)
    }

    fn side(&self, a: (f32, f32), b: (f32, f32)) -> Line {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let long = dx.hypot(dy).max(1.0);
        let (along_x, along_y) = (dx / long, dy / long);
        // The corners go around clockwise, so the paper is to the right of the way.
        let (in_x, in_y) = (-along_y, along_x);
        let reach = (self.width.max(self.height) as f32 * 0.014).ceil() as i32;
        let brightness = |step: f32, off: f32| {
            (-2..=2)
                .map(|side| {
                    let step = step + side as f32 * 1.5;
                    self.at(
                        a.0 + along_x * step + in_x * off,
                        a.1 + along_y * step + in_y * off,
                    )
                })
                .sum::<Option<f32>>()
                .map(|sum| sum / 5.0)
        };
        let mut places = Vec::new();
        for sample in 3..=61 {
            let step = long * sample as f32 / 64.0;
            let mut best = (EDGE, None);
            for off in -reach..=reach {
                let off = off as f32;
                let inner = brightness(step, off + 1.0).zip(brightness(step, off + 2.0));
                let outer = brightness(step, off - 1.0).zip(brightness(step, off - 2.0));
                let Some(((a, b), (c, d))) = inner.zip(outer) else {
                    continue;
                };
                let rise = (a + b - c - d) / 2.0;
                if rise > best.0 {
                    best = (rise, Some(off));
                }
            }
            places.extend(best.1.map(|off| (step, off)));
        }
        let (slope, start) = if places.len() >= 20 {
            fit(&places)
        } else {
            (0.0, 0.0)
        };
        // From both ends of the side, moved.
        let from = (a.0 + in_x * start, a.1 + in_y * start);
        let end = start + slope * long;
        let to = (b.0 + in_x * end, b.1 + in_y * end);
        let long = (to.0 - from.0).hypot(to.1 - from.1).max(1.0);
        let (cos, sin) = (-(to.1 - from.1) / long, (to.0 - from.0) / long);
        Line {
            cos,
            sin,
            distance: from.0 * cos + from.1 * sin,
        }
    }
}

/// A straight line through most of the points. A few that are far off do not matter.
fn fit(places: &[(f32, f32)]) -> (f32, f32) {
    let middle = |mut values: Vec<f32>| {
        values.sort_by(f32::total_cmp);
        values[values.len() / 2]
    };
    let half = places.len() / 2;
    let slopes = (0..places.len() - half)
        .map(|at| (places[at + half].1 - places[at].1) / (places[at + half].0 - places[at].0));
    let slope = middle(slopes.collect());
    let start = middle(
        places
            .iter()
            .map(|(step, off)| off - slope * step)
            .collect(),
    );
    let near = places
        .iter()
        .filter(|(step, off)| (off - slope * step - start).abs() < 2.5);
    let (mut n, mut x, mut y, mut xx, mut xy) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (step, off) in near {
        n += 1.0;
        x += step;
        y += off;
        xx += step * step;
        xy += step * off;
    }
    let det = n * xx - x * x;
    if n < 8.0 || det <= 0.0 {
        return (slope, start);
    }
    let slope = (n * xy - x * y) / det;
    (slope, (y - slope * x) / n)
}

/// How wide the sheet is compared to its height, seen from straight above. Something close to A4
/// is taken to be A4.
pub fn paper_shape(corners: &Corners, width: f32, height: f32) -> f32 {
    // Nearly all phones see about the same angle, as a lens of 26 mm did on film.
    let far = 0.76 * width.max(height);
    let [a, b, d, c] =
        corners.map(|(x, y)| [((x - 0.5) * width) / far, ((y - 0.5) * height) / far, 1.0]);
    let cross = |p: [f32; 3], q: [f32; 3]| {
        [
            p[1] * q[2] - p[2] * q[1],
            p[2] * q[0] - p[0] * q[2],
            p[0] * q[1] - p[1] * q[0],
        ]
    };
    let dot = |p: [f32; 3], q: [f32; 3]| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
    // The sides of a rectangle in space, up to a common factor.
    let (across, down) = (
        dot(cross(a, d), c) / dot(cross(b, d), c),
        dot(cross(a, d), b) / dot(cross(c, d), b),
    );
    let side = |part: f32, corner: [f32; 3]| {
        let side = [0, 1, 2].map(|at| part * corner[at] - a[at]);
        dot(side, side).sqrt()
    };
    let shape = side(across, b) / side(down, c);
    if !shape.is_finite() || !(0.05..20.0).contains(&shape) {
        return width / height;
    }
    const A4: f32 = std::f32::consts::SQRT_2;
    match shape {
        s if (s * A4 - 1.0).abs() < 0.13 => 1.0 / A4,
        s if (s / A4 - 1.0).abs() < 0.13 => A4,
        s => s,
    }
}

/// Positive when the corners go around in the right order.
fn area(quad: &[(f32, f32); 4]) -> f32 {
    (0..4)
        .map(|at| {
            let (a, b) = (quad[at], quad[(at + 1) % 4]);
            (a.0 * b.1 - b.0 * a.1) / 2.0
        })
        .sum()
}

fn is_sheet(quad: &[(f32, f32); 4]) -> bool {
    let side = |at: usize| {
        let (a, b) = (quad[at % 4], quad[(at + 1) % 4]);
        (b.0 - a.0, b.1 - a.1)
    };
    let long = |at| side(at).0.hypot(side(at).1);
    let square = (0..4).all(|at| {
        let (a, b) = (side(at), side(at + 1));
        // Between about 50 and 130 degrees, and never turned inside out.
        let (cross, dot) = (a.0 * b.1 - a.1 * b.0, a.0 * b.0 + a.1 * b.1);
        cross > 0.0 && dot.abs() < 0.64 * long(at) * long(at + 1)
    });
    let alike = |a: f32, b: f32| a.min(b) > 0.5 * a.max(b);
    square && alike(long(0), long(2)) && alike(long(1), long(3))
}

/// Takes away shadows and yellow light: whatever is as bright as the paper around it becomes white.
/// With `ink`, colors go too. `pixels` are red, green, blue and one more byte that stays.
pub fn clean_paper(pixels: &mut [u8], width: usize, height: usize, ink: bool) {
    if width == 0 || height == 0 || pixels.len() != width * height * 4 {
        return;
    }
    let cell = (width.max(height) / 48).max(8);
    let (across, down) = (width.div_ceil(cell), height.div_ceil(cell));
    let mut paper = vec![[0.0f32; 3]; across * down];
    for row in 0..down {
        for column in 0..across {
            // Paper is among the brightest in every cell, unless a picture covers all of it.
            let mut counts = [[0u32; 256]; 3];
            let mut total = 0;
            for y in (row * cell..((row + 1) * cell).min(height)).step_by(2) {
                for x in (column * cell..((column + 1) * cell).min(width)).step_by(2) {
                    let at = (y * width + x) * 4;
                    for color in 0..3 {
                        counts[color][usize::from(pixels[at + color])] += 1;
                    }
                    total += 1;
                }
            }
            paper[row * across + column] = counts.map(|counts| share(&counts, total, 85));
        }
    }
    let mut usual = [0.0f32; 3];
    for color in 0..3 {
        let mut all: Vec<f32> = paper.iter().map(|cell| cell[color]).collect();
        all.sort_by(f32::total_cmp);
        usual[color] = all[all.len() * 3 / 4];
    }
    // A dark picture on the page is not a shadow.
    for cell in &mut paper {
        for color in 0..3 {
            cell[color] = cell[color].max(usual[color] * 0.45).max(1.0);
        }
    }
    let paper = smooth(&smooth(&paper, across, down), across, down);
    // Small letters come out of a camera soft, and thin strokes would go away with the shadows.
    let light: Vec<u8> = pixels.as_chunks().0.iter().map(brightness).collect();
    let reach = (width.max(height) / 1100).max(1);
    let soft = blur(&blur(&light, width, height, reach), width, height, reach);

    for y in 0..height {
        let (row, next_row, low) = between(y, cell, down);
        for x in 0..width {
            let (column, next_column, right) = between(x, cell, across);
            let at = (y * width + x) * 4;
            let mut clean = [0.0f32; 3];
            let detail = f32::from(light[y * width + x]) - f32::from(soft[y * width + x]);
            for color in 0..3 {
                let mix = |row: usize| {
                    paper[row * across + column][color] * (1.0 - right)
                        + paper[row * across + next_column][color] * right
                };
                let white = mix(row) * (1.0 - low) + mix(next_row) * low;
                clean[color] = (f32::from(pixels[at + color]) + detail) / white;
            }
            if ink {
                let light = clean[0] * 0.3 + clean[1] * 0.59 + clean[2] * 0.11;
                clean = [curve(light, 0.35, 0.82); 3];
            } else {
                clean = clean.map(|light| curve(light, 0.14, 0.95));
            }
            for color in 0..3 {
                pixels[at + color] = (clean[color] * 255.0 + 0.5) as u8;
            }
        }
    }
}

fn brightness(pixel: &[u8; 4]) -> u8 {
    ((u32::from(pixel[0]) * 77 + u32::from(pixel[1]) * 151 + u32::from(pixel[2]) * 28) >> 8) as u8
}

/// The mean of the pixels up to `reach` away.
fn blur(light: &[u8], width: usize, height: usize, reach: usize) -> Vec<u8> {
    let size = 2 * reach as u32 + 1;
    let mut rows = vec![0u8; light.len()];
    for (from, to) in light.chunks_exact(width).zip(rows.chunks_exact_mut(width)) {
        let at = |x: usize| u32::from(from[x.min(width - 1)]);
        let mut sum = at(0) * (reach as u32 + 1) + (1..=reach).map(at).sum::<u32>();
        for (x, to) in to.iter_mut().enumerate() {
            *to = (sum / size) as u8;
            sum = sum + at(x + reach + 1) - at(x.saturating_sub(reach));
        }
    }
    let mut out = vec![0u8; light.len()];
    let row = |y: usize| &rows[y.min(height - 1) * width..][..width];
    let mut sums: Vec<u32> = row(0)
        .iter()
        .map(|v| u32::from(*v) * (reach as u32 + 1))
        .collect();
    for y in 1..=reach {
        sums.iter_mut()
            .zip(row(y))
            .for_each(|(sum, v)| *sum += u32::from(*v));
    }
    for (y, to) in out.chunks_exact_mut(width).enumerate() {
        let (next, last) = (row(y + reach + 1), row(y.saturating_sub(reach)));
        for (x, (to, sum)) in to.iter_mut().zip(&mut sums).enumerate() {
            *to = (*sum / size) as u8;
            *sum = *sum + u32::from(next[x]) - u32::from(last[x]);
        }
    }
    out
}

/// The brightness that `percent` of the pixels stay below.
fn share(counts: &[u32; 256], total: u32, percent: u32) -> f32 {
    let mut seen = 0;
    for (value, count) in counts.iter().enumerate() {
        seen += count;
        if seen * 100 >= total * percent {
            return value as f32;
        }
    }
    255.0
}

fn smooth(cells: &[[f32; 3]], across: usize, down: usize) -> Vec<[f32; 3]> {
    let mut result = Vec::with_capacity(cells.len());
    for row in 0..down {
        for column in 0..across {
            let (mut sum, mut count) = ([0.0; 3], 0.0);
            for near_row in row.saturating_sub(1)..(row + 2).min(down) {
                for near in &cells[near_row * across + column.saturating_sub(1)
                    ..near_row * across + (column + 2).min(across)]
                {
                    (0..3).for_each(|color| sum[color] += near[color]);
                    count += 1.0;
                }
            }
            result.push(sum.map(|sum| sum / count));
        }
    }
    result
}

/// The two cells whose middles a pixel lies between, and how near it is to the second.
fn between(at: usize, cell: usize, count: usize) -> (usize, usize, f32) {
    let place = ((at as f32 + 0.5) / cell as f32 - 0.5).max(0.0);
    let first = (place as usize).min(count - 1);
    (first, (first + 1).min(count - 1), place.fract())
}

fn curve(light: f32, black: f32, white: f32) -> f32 {
    ((light - black) / (white - black)).clamp(0.0, 1.0)
}

/// A page of a PDF: a JPEG in color and its size in pixels.
pub struct Sheet {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Puts each picture on a page of its own, about as large as A4.
pub fn write_pdf(sheets: &[Sheet]) -> Vec<u8> {
    let mut pdf = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut places = Vec::new();
    let mut object = |pdf: &mut Vec<u8>, head: String, stream: Option<&[u8]>| {
        places.push(pdf.len());
        let _ = write!(pdf, "{} 0 obj\n{head}\n", places.len());
        if let Some(stream) = stream {
            pdf.extend_from_slice(b"stream\n");
            pdf.extend_from_slice(stream);
            pdf.extend_from_slice(b"\nendstream\n");
        }
        pdf.extend_from_slice(b"endobj\n");
    };
    object(&mut pdf, "<< /Type /Catalog /Pages 2 0 R >>".into(), None);
    let kids: Vec<String> = (0..sheets.len())
        .map(|page| format!("{} 0 R", 3 + page * 3))
        .collect();
    let pages = format!(
        "<< /Type /Pages /Count {} /Kids [{}] >>",
        sheets.len(),
        kids.join(" ")
    );
    object(&mut pdf, pages, None);
    for (page, sheet) in sheets.iter().enumerate() {
        let (width, height) = (sheet.width.max(1) as f32, sheet.height.max(1) as f32);
        // In points: A4 is 595 by 842.
        let scale = (595.0 / width.min(height)).min(842.0 / width.max(height));
        let (wide, high) = (width * scale, height * scale);
        let first = 3 + page * 3;
        let (picture, drawing) = (first + 1, first + 2);
        object(
            &mut pdf,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {wide:.2} {high:.2}] \
                 /Resources << /XObject << /P {picture} 0 R >> >> /Contents {drawing} 0 R >>"
            ),
            None,
        );
        object(
            &mut pdf,
            format!(
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB \
                 /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>",
                sheet.width,
                sheet.height,
                sheet.jpeg.len()
            ),
            Some(&sheet.jpeg),
        );
        let draw = format!("q {wide:.2} 0 0 {high:.2} 0 0 cm /P Do Q");
        object(
            &mut pdf,
            format!("<< /Length {} >>", draw.len()),
            Some(draw.as_bytes()),
        );
    }
    let table = pdf.len();
    let _ = write!(pdf, "xref\n0 {}\n0000000000 65535 f \n", places.len() + 1);
    for place in &places {
        let _ = writeln!(pdf, "{place:010} 00000 n ");
    }
    let _ = write!(
        pdf,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
        places.len() + 1
    );
    pdf
}

/// The JPEG of each page in a PDF from [`write_pdf`]. Nothing for a PDF from anywhere else.
pub fn pdf_pictures(pdf: &[u8]) -> Vec<Vec<u8>> {
    const HEAD: &[u8] = b"/Filter /DCTDecode /Length ";
    let mut pictures = Vec::new();
    let mut rest = pdf;
    while let Some(at) = rest.windows(HEAD.len()).position(|part| part == HEAD) {
        rest = &rest[at + HEAD.len()..];
        let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
        let length = std::str::from_utf8(&rest[..digits])
            .ok()
            .and_then(|text| text.parse().ok());
        let picture = rest[digits..].strip_prefix(b" >>\nstream\n");
        let Some(picture) = picture
            .zip(length)
            .and_then(|(data, length)| data.get(..length))
        else {
            return Vec::new();
        };
        pictures.push(picture.to_vec());
        rest = &rest[digits + picture.len()..];
    }
    pictures
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: usize = 640;
    const HEIGHT: usize = 480;

    /// Draws a sheet with lines of text on a table with some grain.
    fn photo(corners: &[(f32, f32); 4], table: f32, paper: f32) -> Vec<u8> {
        let mut noise = 7u32;
        let mut pixels = Vec::new();
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let grain = (noise >> 24) as f32 / 255.0 * 16.0 - 8.0;
                let at = (x as f32, y as f32);
                let depth = (0..4)
                    .map(|side| {
                        let (a, b) = (corners[side], corners[(side + 1) % 4]);
                        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                        (dx * (at.1 - a.1) - dy * (at.0 - a.0)) / dx.hypot(dy)
                    })
                    .fold(f32::MAX, f32::min);
                let light = match depth {
                    // Light falls in from the left.
                    d if d < 0.0 => table,
                    d if d > 30.0 && y % 16 < 5 && x % 23 < 17 => 60.0,
                    _ => paper - x as f32 * 0.06,
                };
                pixels.push((light + grain).clamp(0.0, 255.0) as u8);
            }
        }
        pixels
    }

    fn assert_near(found: Corners, wanted: &[(f32, f32); 4], most: f32) {
        for (found, wanted) in found.iter().zip(wanted) {
            let off = (found.0 * WIDTH as f32 - wanted.0).hypot(found.1 * HEIGHT as f32 - wanted.1);
            assert!(off < most, "{found:?} is {off} pixels away from {wanted:?}");
        }
    }

    #[test]
    fn finds_sheets_on_a_table() {
        for corners in [
            [(180.0, 40.0), (460.0, 40.0), (460.0, 440.0), (180.0, 440.0)],
            // Seen from below, and turned a little.
            [(210.0, 60.0), (430.0, 50.0), (520.0, 430.0), (130.0, 420.0)],
            [
                (150.0, 110.0),
                (480.0, 40.0),
                (540.0, 360.0),
                (210.0, 430.0),
            ],
        ] {
            for (table, paper) in [(60.0, 220.0), (130.0, 200.0), (20.0, 120.0)] {
                let pixels = photo(&corners, table, paper);
                let found = find_paper(&pixels, WIDTH, HEIGHT, WIDTH);
                let found = found.unwrap_or_else(|| panic!("{corners:?} on {table}"));
                assert!(found.sure);
                assert_near(found.corners, &corners, 2.5);
            }
        }
    }

    #[test]
    fn knows_the_shape_of_a_sheet_seen_from_the_side() {
        for (wide, high, wanted) in [
            (21.0, 29.7, 0.5f32.sqrt()),
            (29.7, 21.0, 2.0f32.sqrt()),
            (8.0, 20.0, 0.4),
            (10.0, 10.0, 1.0),
        ] {
            for (tilt, turn) in [
                (0.0f32, 0.0f32),
                (0.6, 0.0),
                (0.0, 0.5),
                (0.5, 0.3),
                (-0.7, 0.2),
            ] {
                let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
                    let (x, y) = (x * wide / 2.0, y * high / 2.0);
                    let (x, y) = (
                        x * turn.cos() - y * turn.sin(),
                        x * turn.sin() + y * turn.cos(),
                    );
                    let (y, z) = (y * tilt.cos(), 45.0 + y * tilt.sin());
                    (
                        0.5 + 0.76 * 4000.0 * x / z / 3000.0,
                        0.5 + 0.76 * 4000.0 * y / z / 4000.0,
                    )
                });
                let shape = paper_shape(&corners, 3000.0, 4000.0);
                assert!(
                    (shape / wanted - 1.0).abs() < 0.01,
                    "{shape} instead of {wanted}"
                );
            }
        }
        let nothing = paper_shape(&[(0.5, 0.5); 4], 300.0, 400.0);
        assert_eq!(nothing, 0.75);
    }

    #[test]
    fn finds_sheets_that_are_hard_to_see() {
        let corners = [(150.0, 50.0), (490.0, 40.0), (500.0, 440.0), (140.0, 430.0)];
        // Nearly as bright as the table, and darker than it.
        for (table, paper) in [(202.0, 240.0), (235.0, 215.0)] {
            let found = find_paper(&photo(&corners, table, paper), WIDTH, HEIGHT, WIDTH);
            let found = found.unwrap_or_else(|| panic!("paper {paper} on {table}"));
            assert_near(found.corners, &corners, 10.0);
        }
        // The lower end is not in the picture.
        let cut = [(120.0, 60.0), (520.0, 60.0), (520.0, 700.0), (120.0, 700.0)];
        let found = find_paper(&photo(&cut, 70.0, 210.0), WIDTH, HEIGHT, WIDTH).unwrap();
        assert!(!found.sure);
        assert_near(
            found.corners,
            &[cut[0], cut[1], (520.0, 480.0), (120.0, 480.0)],
            10.0,
        );
    }

    #[test]
    fn blurs_evenly() {
        assert_eq!(blur(&[90; 35], 7, 5, 2), vec![90; 35]);
        let mut dot = vec![0; 25];
        dot[12] = 90;
        let soft = blur(&dot, 5, 5, 1);
        assert_eq!((soft[12], soft[6], soft[0]), (10, 10, 0));
    }

    #[test]
    fn finds_nothing_where_there_is_no_sheet() {
        let nowhere = [
            (-90.0, -90.0),
            (-80.0, -90.0),
            (-80.0, -80.0),
            (-90.0, -80.0),
        ];
        assert_eq!(
            find_paper(&photo(&nowhere, 90.0, 200.0), WIDTH, HEIGHT, WIDTH),
            None
        );
        // Text alone, closer than the edges of its sheet.
        let around = [
            (-90.0, -90.0),
            (900.0, -90.0),
            (900.0, 900.0),
            (-90.0, 900.0),
        ];
        assert_eq!(
            find_paper(&photo(&around, 90.0, 200.0), WIDTH, HEIGHT, WIDTH),
            None
        );
        assert_eq!(find_paper(&[0; 10], WIDTH, HEIGHT, WIDTH), None);
        assert_eq!(find_paper(&[], 0, 0, 0), None);
    }

    #[test]
    fn makes_shadows_white_and_keeps_ink() {
        let (width, height) = (400, 560);
        for ink in [false, true] {
            let mut pixels = Vec::new();
            for y in 0..height {
                for x in 0..width {
                    // Half as bright on the far side, and more yellow than white.
                    let light = 1.0 - 0.5 * x as f32 / width as f32;
                    let part = if y % 40 < 6 && x % 10 < 7 { 0.2 } else { 1.0 };
                    let color = [235.0, 220.0, 180.0].map(|c| (c * light * part) as u8);
                    pixels.extend([color[0], color[1], color[2], 255]);
                }
            }
            clean_paper(&mut pixels, width, height, ink);
            for (index, pixel) in pixels.chunks(4).enumerate() {
                let (x, y) = (index % width, index / width);
                if y % 40 < 6 && x % 10 < 7 {
                    assert!(pixel[..3].iter().all(|c| *c < 90), "{pixel:?} at {x} {y}");
                } else {
                    assert!(pixel[..3].iter().all(|c| *c > 240), "{pixel:?} at {x} {y}");
                }
                assert_eq!(pixel[3], 255);
            }
        }
        clean_paper(&mut [1, 2, 3], 1, 1, false);
    }

    #[test]
    fn writes_a_pdf_that_can_be_found_through_its_table() {
        let sheet = |width, height| Sheet {
            jpeg: b"\xff\xd8 picture \xff\xd9".to_vec(),
            width,
            height,
        };
        let pdf = write_pdf(&[sheet(1654, 2339), sheet(2339, 1654)]);
        assert_eq!(
            pdf_pictures(&pdf),
            vec![b"\xff\xd8 picture \xff\xd9".to_vec(); 2]
        );
        assert!(pdf_pictures(&pdf[..pdf.len() / 2]).len() < 2);
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Count 2 /Kids [3 0 R 6 0 R]"));
        assert!(text.contains("[0 0 595.00 841.42]") && text.contains("[0 0 841.42 595.00]"));
        let tail = &pdf[pdf.len() - 40..];
        let tail = String::from_utf8_lossy(tail);
        let table: usize = tail.lines().rev().nth(1).unwrap().parse().unwrap();
        let table = std::str::from_utf8(&pdf[table..]).unwrap();
        for (index, line) in table.lines().skip(3).take(8).enumerate() {
            let place: usize = line[..10].parse().unwrap();
            assert!(pdf[place..].starts_with(format!("{} 0 obj", index + 1).as_bytes()));
        }
    }
}

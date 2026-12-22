//! Powell NEWUOA specialized to the N+2 interpolation points used by
//! IW3D_improve_warp. Based on M.J.D. Powell's NEWUOA and AFNI's
//! powell_newuoa.f, powell_int.c. ZMAT has just one positive column.
//! Keep the model in double precision, even with a single precision scorer.
#![allow(clippy::needless_range_loop)] // Match the indexed matrix recurrences.
use super::{invalid, HermiteGrid, Result};

type Vector = Vec<f64>;
type Matrix = Vec<Vector>;
const START: f64 = 0.333;

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn sq(a: &[f64]) -> f64 {
    dot(a, a)
}
fn distance(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum()
}
fn combine(a: &[f64], b: &[f64], u: f64, v: f64) -> Vector {
    a.iter().zip(b).map(|(x, y)| u * x + v * y).collect()
}
fn axpy(a: &mut [f64], k: f64, b: &[f64]) {
    for (x, y) in a.iter_mut().zip(b) {
        *x += k * y;
    }
}

// TRSAPP and BIGLAG refine the best of 50 equally spaced angles using
// the two neighboring values. The latter maximizes absolute magnitude.
fn rotate(max_abs: bool, initial: f64, f: impl Fn(f64, f64) -> f64) -> (f64, f64) {
    let step = std::f64::consts::TAU / 50.;
    let mut values = [0.; 50];
    let mut best = 0;
    values[0] = initial;
    for i in 1..50 {
        let a = i as f64 * step;
        values[i] = f(a.cos(), a.sin());
        let better = if max_abs {
            values[i].abs() > values[best].abs()
        } else {
            values[i] < values[best]
        };
        if better {
            best = i;
        }
    }
    let left = values[(best + 49) % 50] - values[best];
    let right = values[(best + 1) % 50] - values[best];
    let frac = if left + right != 0. {
        0.5 * (left - right) / (left + right)
    } else {
        0.
    };
    let a = (best as f64 + frac) * step;
    (a.cos(), a.sin())
}

struct Model {
    base: Vector,
    opt: Vector,
    best: usize,
    x: Matrix,
    f: Vector,
    b: Matrix,
    z: Vector,
    g: Vector,
    h: Matrix,
    pq: Vector,
    resets: usize,
}

struct Change {
    w: Vector,
    lag: Vector,
    beta: f64,
}
impl Model {
    fn new(base: Vector, f: Vector) -> Self {
        let n = base.len();
        let m = n + 2;
        let mut x = vec![vec![0.; n]; m];
        let mut b = vec![vec![0.; n]; m + n];
        let mut h = vec![vec![0.; n]; n];
        let mut g = vec![0.; n];
        let mut z = vec![0.; m];
        for j in 0..n {
            x[j + 1][j] = START;
            g[j] = (f[j + 1] - f[0]) / START;
            if j != 0 {
                b[0][j] = -1. / START;
                b[j + 1][j] = 1. / START;
                b[m + j][j] = -0.5 * START * START;
            }
        }
        x[m - 1][0] = -START;
        b[1][0] = 0.5 / START;
        b[m - 1][0] = -b[1][0];
        z[1] = 0.5f64.sqrt() / (START * START);
        z[0] = -2. * z[1];
        z[m - 1] = z[1];
        let t = (f[0] - f[m - 1]) / START;
        h[0][0] = (g[0] - t) / START;
        g[0] = 0.5 * (g[0] + t);
        let best = (0..m).min_by(|&i, &j| f[i].total_cmp(&f[j])).unwrap();
        Self {
            base,
            opt: x[best].clone(),
            best,
            x,
            f,
            b,
            z,
            g,
            h,
            pq: vec![0.; m],
            resets: 0,
        }
    }

    fn hessian(&self, d: &[f64]) -> Vector {
        let mut hd = vec![0.; d.len()];
        for (x, p) in self.x.iter().zip(&self.pq) {
            axpy(&mut hd, dot(x, d) * p, x);
        }
        for j in 0..d.len() {
            for i in 0..=j {
                if i < j {
                    hd[j] += self.h[j][i] * d[i];
                }
                hd[i] += self.h[j][i] * d[j];
            }
        }
        hd
    }

    // Truncated conjugate gradients, then a two-dimensional search on
    // the trust sphere if the step is limited by its boundary.
    fn trsapp(&self, delta: f64) -> (Vector, f64) {
        let n = self.g.len();
        let mut g = self.hessian(&self.opt);
        axpy(&mut g, 1., &self.g);
        let mut step = vec![0.; n];
        let mut hs = step.clone();
        let mut d: Vector = g.iter().map(|x| -x).collect();
        let start = sq(&d);
        let mut gg = start;
        if gg == 0. {
            return (step, 0.);
        }
        let mut red = 0.;
        let mut curve = f64::INFINITY;
        let mut it = 0;
        loop {
            it += 1;
            let remaining = delta * delta - sq(&step);
            let ds = dot(&d, &step);
            let dd = sq(&d);
            let bound = remaining / (ds + (ds * ds + dd * remaining).sqrt());
            let hd = self.hessian(&d);
            let dhd = dot(&d, &hd);
            let mut alpha = bound;
            if dhd > 0. {
                curve = curve.min(dhd / dd);
                alpha = alpha.min(gg / dhd);
            }
            let gain = alpha * (gg - 0.5 * alpha * dhd);
            red += gain;
            axpy(&mut step, alpha, &d);
            axpy(&mut hs, alpha, &hd);
            let old = gg;
            gg = sq(&combine(&g, &hs, 1., 1.));
            if alpha >= bound {
                break;
            }
            if gain <= 0.01 * red || gg <= 0.0001 * start || it == n {
                return (step, curve);
            }
            for i in 0..n {
                d[i] = (gg / old) * d[i] - g[i] - hs[i];
            }
            if dot(&d, &step) <= 0. {
                return (step, curve);
            }
            if sq(&step) >= delta * delta {
                break;
            }
        }
        let r2 = delta * delta;
        while gg > 0.0001 * start {
            let sg = dot(&step, &g);
            let shs = dot(&step, &hs);
            let sk = sg + shs;
            if sk / (gg * r2).sqrt() <= -0.99 {
                break;
            }
            it += 1;
            let t = (r2 * gg - sk * sk).sqrt();
            if t <= 0. {
                break;
            }
            for i in 0..n {
                d[i] = (r2 / t) * (g[i] + hs[i]) - (sk / t) * step[i];
            }
            let hd = self.hessian(&d);
            let (dg, dhs) = (dot(&d, &g), dot(&hd, &step));
            let cf = 0.5 * (shs - dot(&hd, &d));
            let (c, s) = rotate(false, sg + cf, |c, s| {
                (sg + cf * c) * c + (dg + dhs * c) * s
            });
            let gain = sg + cf - (sg + cf * c) * c - (dg + dhs * c) * s;
            step = combine(&step, &d, c, s);
            hs = combine(&hs, &hd, c, s);
            gg = sq(&combine(&g, &hs, 1., 1.));
            red += gain;
            if it >= n || gain <= 0.01 * red {
                break;
            }
        }
        (step, 0.)
    }

    // Geometry repair: maximize the modulus of the kth Lagrange function.
    fn biglag(&self, k: usize, r: f64) -> Vector {
        let mut d = combine(&self.x[k], &self.opt, 1., -1.);
        let mut gc = self.b[k].clone();
        let mut gd = vec![0.; d.len()];
        for (x, z) in self.x.iter().zip(&self.z) {
            let h = self.z[k] * z;
            axpy(&mut gc, h * dot(x, &self.opt), x);
            axpy(&mut gd, h * dot(x, &d), x);
        }
        let (sp, dhd, dd, gg) = (dot(&d, &gc), dot(&d, &gd), sq(&d), sq(&gc));
        let mut scale = r / dd.sqrt();
        if sp * dhd < 0. {
            scale = -scale;
        }
        let tau = scale * (sp.abs() + 0.5 * scale * dhd.abs());
        let add = sp * sp > 0.99 * dd * gg || gg * (r * r) < 0.01 * tau * tau;
        for i in 0..d.len() {
            d[i] *= scale;
            gd[i] *= scale;
        }
        let mut s = if add {
            combine(&gc, &gd, 1., 1.)
        } else {
            gc.clone()
        };
        for _ in 0..d.len() {
            if !orthogonalize(&d, &mut s) {
                break;
            }
            let mut w = vec![0.; d.len()];
            for (x, z) in self.x.iter().zip(&self.z) {
                axpy(&mut w, self.z[k] * z * dot(x, &s), x);
            }
            let a = 0.5 * dot(&s, &w);
            let (b, c) = (dot(&d, &gc), dot(&s, &gc));
            let (u, v) = (0.5 * dot(&d, &gd) - a, dot(&s, &gd));
            let f = |co: f64, si: f64| a + (b + u * co) * co + (c + v * co) * si;
            // BIGLAG seeds TAUBEG as (cf1 + cf2) + cf4. Evaluating
            // f(1,0) regroups the sum, which can break a later distance tie.
            let begin = a + b + u;
            let (co, si) = rotate(true, begin, f);
            d = combine(&d, &s, co, si);
            if f(co, si).abs() <= 1.1 * begin.abs() {
                break;
            }
            gd = combine(&gd, &w, co, si);
            s = combine(&gc, &gd, 1., 1.);
        }
        d
    }
    // Recenter when a small step would lose precision against the current optimum.
    fn shift(&mut self) {
        let n = self.opt.len();
        let m = self.x.len();
        let q = sq(&self.opt);
        let mut w = vec![0.; m];
        for k in 0..m {
            let s = dot(&self.x[k], &self.opt);
            axpy(&mut self.g, self.pq[k] * s, &self.x[k]);
            let s = s - 0.5 * q;
            w[k] = s * self.z[k];
            axpy(&mut self.x[k], -0.5, &self.opt);
            let v = combine(&self.x[k], &self.opt, s, 0.25 * q);
            for i in 0..n {
                for j in 0..=i {
                    self.b[m + i][j] += self.b[k][i] * v[j];
                    self.b[m + i][j] += v[i] * self.b[k][j];
                }
            }
        }
        let mut v = vec![0.; n];
        let sum = self.z.iter().sum::<f64>();
        for j in 0..n {
            v[j] = 0.25 * q * sum * self.opt[j];
            for k in 0..m {
                v[j] += w[k] * self.x[k][j];
            }
            for k in 0..m {
                self.b[k][j] += v[j] * self.z[k];
            }
        }
        for i in 0..n {
            for j in 0..=i {
                self.b[m + i][j] += v[i] * v[j];
            }
        }
        for j in 0..n {
            w[j] = 0.;
            for k in 0..m {
                w[j] += self.pq[k] * self.x[k][j];
                self.x[k][j] -= 0.5 * self.opt[j];
            }
            for i in 0..=j {
                if i < j {
                    self.g[j] += self.h[j][i] * self.opt[i];
                }
                self.g[i] += self.h[j][i] * self.opt[j];
                self.h[j][i] += w[i] * self.opt[j];
                self.h[j][i] += self.opt[i] * w[j];
                self.b[m + i][j] = self.b[m + j][i];
            }
        }
        axpy(&mut self.base, 1., &self.opt);
        self.opt.fill(0.);
    }

    fn change(&self, d: &[f64], dsq: f64) -> Change {
        let m = self.x.len();
        let mut w = vec![0.; self.b.len()];
        let mut lag = w.clone();
        for k in 0..m {
            let a = dot(&self.x[k], d);
            w[k] = a * (0.5 * a + dot(&self.x[k], &self.opt));
            lag[k] = dot(&self.b[k], d);
        }
        let z = dot(&self.z, &w);
        axpy(&mut lag, z, &self.z);
        let mut sum = 0.;
        for j in 0..d.len() {
            let mut s = 0.;
            for i in 0..m {
                s += w[i] * self.b[i][j];
            }
            sum += s * d[j];
            for k in 0..d.len() {
                s += self.b[m + j][k] * d[k];
            }
            lag[m + j] = s;
            sum += s * d[j];
        }
        let dx = dot(d, &self.opt);
        let beta = dx * dx + dsq * (sq(&self.opt) + dx + dx + 0.5 * dsq) - z * z - sum;
        lag[self.best] += 1.;
        Change { w, lag, beta }
    }

    // BIGDEN fallback. Evaluate the denominator directly on the circle
    // instead of expanding the fourth-order trigonometric polynomial.
    fn bigden(&self, k: usize, d: &mut Vector, change: &mut Change) {
        let mut s = combine(&self.x[k], &self.opt, 1., -1.);
        let dd = sq(d);
        let mut test = dot(d, &s).powi(2) / sq(&s);
        if test > 0.99 * dd {
            for x in &self.x {
                let v = combine(x, &self.opt, 1., -1.);
                let h = dot(d, &v).powi(2) / sq(&v);
                if h < test {
                    test = h;
                    s = v;
                }
            }
        }
        let m = self.x.len();
        let alpha = self.z[k] * self.z[k];
        let mut saved = 0f64;
        for it in 0..d.len() {
            if !orthogonalize(d, &mut s) {
                break;
            }
            let denom = |c: &Change| alpha * c.beta + c.lag[k].powi(2);
            let old = denom(change);
            let (co, si) = rotate(true, old, |co, si| {
                denom(&self.change(&combine(d, &s, co, si), sq(d)))
            });
            *d = combine(d, &s, co, si);
            *change = self.change(d, sq(d));
            let now = denom(change);
            if it > 0 {
                saved = saved.max(old);
            }
            if now.abs() <= 1.1 * saved.abs() {
                break;
            }
            saved = now;
            let v = combine(&self.opt, d, 1., 1.);
            let a = dot(d, &v);
            let b = sq(&v);
            let tau = change.lag[k];
            for i in 0..d.len() {
                s[i] =
                    tau * self.b[k][i] + alpha * (a * self.opt[i] + b * d[i] - change.lag[m + i]);
            }
            for j in 0..m {
                axpy(
                    &mut s,
                    (tau * self.z[k] * self.z[j] - alpha * change.lag[j]) * dot(&self.x[j], &v),
                    &self.x[j],
                );
            }
        }
    }

    fn update(&mut self, k: usize, mut change: Change, new: Vector, f: f64, error: f64) -> bool {
        let Change {
            ref mut lag,
            ref mut w,
            beta,
        } = change;
        let m = self.x.len();
        let zk = self.z[k];
        let alpha = zk * zk;
        let tau = lag[k];
        let denom = alpha * beta + tau * tau;
        if denom == 0. || !denom.is_finite() {
            return false;
        }
        lag[k] -= 1.;
        let r = denom.abs().sqrt();
        for i in 0..m {
            w[i] = zk * self.z[i];
            self.z[i] = (tau / r) * self.z[i] - (zk / r) * lag[i];
        }
        for j in 0..new.len() {
            let col = m + j;
            w[col] = self.b[k][j];
            let a = (alpha * lag[col] - tau * w[col]) / denom;
            let b = (-beta * w[col] - tau * lag[col]) / denom;
            for i in 0..=col {
                // Preserve Powell's left-to-right addition. Regrouping
                // changes distance ties in later geometry repairs.
                self.b[i][j] += a * lag[i];
                self.b[i][j] += b * w[i];
                if i >= m {
                    self.b[col][i - m] = self.b[i][j];
                }
            }
        }
        self.f[k] = f;
        for i in 0..new.len() {
            let t = self.pq[k] * self.x[k][i];
            for j in 0..=i {
                self.h[i][j] += t * self.x[k][j];
            }
        }
        self.pq[k] = 0.;
        axpy(&mut self.pq, error * self.z[k], &self.z);
        axpy(&mut self.g, error, &self.b[k]);
        self.x[k] = new;
        true
    }
    fn check_gradient(&mut self, ratio: f64) {
        if ratio.abs() > 0.01 {
            self.resets = 0;
            return;
        }
        let v: Vector = self.f.iter().map(|x| x - self.f[self.best]).collect();
        let mut g = vec![0.; self.g.len()];
        for (b, &f) in self.b.iter().zip(&v) {
            axpy(&mut g, f, b);
        }
        self.resets += 1;
        if sq(&self.g) < 100. * sq(&g) {
            self.resets = 0;
        }
        if self.resets >= 3 {
            self.g = g;
            for row in &mut self.h {
                row.fill(0.);
            }
            self.pq.fill(0.);
            axpy(&mut self.pq, dot(&v, &self.z), &self.z);
            self.resets = 0;
        }
    }
}
fn orthogonalize(d: &[f64], s: &mut [f64]) -> bool {
    let (dd, ss, sp) = (sq(d), sq(s), dot(d, s));
    let t = dd * ss - sp * sp;
    if t <= 1e-8 * dd * ss {
        return false;
    }
    for i in 0..s.len() {
        s[i] = (dd * s[i] - sp * d[i]) / t.sqrt();
    }
    true
}

// NEWUOB. Use the first N+2 scores as a batch, then each new point
// depends on the immediately preceding observation.
fn run(
    base: Vector,
    end: f64,
    score: &mut impl FnMut(&[Vector]) -> Result<Vector>,
) -> Result<(Vector, bool)> {
    let n = base.len();
    let m = n + 2;
    let mut init = vec![base.clone(); m];
    for j in 0..n {
        init[j + 1][j] += START;
    }
    init[m - 1][0] -= START;
    let f = score(&init)?;
    let mut model = Model::new(base, f);
    let mut best = model.f[model.best];
    let mut nf = m;
    let mut saved = nf;
    let (mut rho, mut delta) = (START, START);
    let mut errors = [0f64; 3];
    let mut ratio = 0.;
    let mut norm = 0.;
    let mut geometry: Option<(usize, f64)> = None;
    let mut retry = false;
    while nf < 8 * n + 31 {
        let (mut d, dsq, mut shrink);
        let mut short = false;
        if let Some((_, r)) = geometry {
            d = vec![];
            dsq = r * r;
            shrink = false;
        } else {
            let (step, curve) = model.trsapp(delta);
            d = step;
            dsq = sq(&d);
            norm = delta.min(dsq.sqrt());
            short = norm < 0.5 * rho;
            shrink = false;
            if short {
                delta *= 0.1;
                ratio = -1.;
                if delta <= 1.5 * rho {
                    delta = rho;
                }
                shrink = nf > saved + 2 && errors.iter().all(|&e| e < 0.125 * curve * rho * rho);
            }
        }
        if !short {
            if dsq <= 0.001 * sq(&model.opt) {
                model.shift();
            }
            if let Some((k, r)) = geometry {
                d = model.biglag(k, r);
            }
            let mut change = model.change(&d, dsq);
            if let Some((k, _)) = geometry {
                if (1. + model.z[k].powi(2) * change.beta / change.lag[k].powi(2)).abs() <= 0.8 {
                    model.bigden(k, &mut d, &mut change);
                }
            }
            let new = combine(&model.opt, &d, 1., 1.);
            let f = score(&[combine(&model.base, &new, 1., 1.)])?[0];
            nf += 1;
            let mut pred = 0.;
            for j in 0..n {
                pred += d[j] * model.g[j];
                for i in 0..=j {
                    let mut a = d[i] * new[j] + d[j] * model.opt[i];
                    if i == j {
                        a *= 0.5;
                    }
                    pred += a * model.h[j][i];
                }
            }
            for k in 0..m {
                pred += model.pq[k] * change.w[k];
            }
            let diff = f - best - pred;
            errors = [diff.abs(), errors[0], errors[1]];
            if norm > rho {
                saved = nf;
            }
            let old = best;
            if f < best {
                best = f;
                model.opt.clone_from(&new);
            }
            let mut chosen = geometry.map(|g| g.0);
            if geometry.is_none() {
                if pred >= 0. || !pred.is_finite() {
                    retry = true;
                    break;
                }
                ratio = (f - old) / pred;
                delta = if ratio <= 0.1 {
                    0.5 * norm
                } else if ratio <= 0.7 {
                    (0.5 * delta).max(norm)
                } else {
                    (0.5 * delta).max(norm + norm)
                };
                if delta <= 1.5 * rho {
                    delta = rho;
                }
                let radius = (0.1 * delta).max(rho).powi(2);
                let mut limit = if f >= old { 1. } else { 0. };
                for k in 0..m {
                    if f >= old && k == model.best {
                        continue;
                    }
                    let mut det = (change.beta * model.z[k].powi(2) + change.lag[k].powi(2)).abs();
                    let dist = distance(&model.x[k], &model.opt);
                    if dist > radius {
                        let r = dist / radius;
                        det *= r * r * r;
                    }
                    if det > limit {
                        limit = det;
                        chosen = Some(k);
                    }
                }
            }
            if let Some(k) = chosen {
                if !model.update(k, change, new, f, diff) {
                    retry = true;
                    break;
                }
                if geometry.is_none() && delta == rho {
                    model.check_gradient(ratio);
                }
                if f < old {
                    model.best = k;
                }
                if geometry.take().is_some() || f <= old + 0.1 * pred {
                    continue;
                }
            }
        }
        if !shrink {
            let mut far = 4. * delta * delta;
            for k in 0..m {
                let dist = distance(&model.x[k], &model.opt);
                if dist > far {
                    far = dist;
                    geometry = Some((k, (0.1 * far.sqrt()).min(0.5 * delta).max(rho)));
                }
            }
            if geometry.is_some() || ratio > 0. || delta.max(norm) > rho {
                continue;
            }
        }
        if rho > end {
            delta = 0.5 * rho;
            ratio = rho / end;
            rho = if ratio <= 16. {
                end
            } else if ratio <= 250. {
                ratio.sqrt() * end
            } else {
                0.1 * rho
            };
            delta = delta.max(rho);
            saved = nf;
        } else {
            if short {
                let new = combine(&model.opt, &d, 1., 1.);
                if score(&[combine(&model.base, &new, 1., 1.)])?[0] < best {
                    model.opt = new;
                }
            }
            break;
        }
    }
    Ok((combine(&model.base, &model.opt, 1., 1.), retry))
}

fn constrain(x: &mut [f64], ball: bool, output: bool) {
    for u in x.iter_mut() {
        if !u.is_finite() || u.abs() > 9.9 {
            *u = 0.5;
        }
        if !ball || output {
            *u = (*u - 2. * (0.5 * (*u + 1.)).floor()).abs();
        }
    }
    if ball {
        let norm = x.iter().map(|u| (u - 0.5) * (u - 0.5)).sum::<f64>();
        if norm > 0.25 {
            for u in x {
                *u = 0.5 + (*u - 0.5) * (0.25 / norm);
            }
        }
    }
}

impl HermiteGrid {
    /// Optimize one patch with AFNI's constrained NEWUOA schedule. Score
    /// one or more trials in order, returning a finite cost for each.
    /// Coefficients use the usual xyz-interleaved voxel convention. Internally
    /// NEWUOA visits all x terms first, then y and z, as in 3dQwarp.
    pub fn newuoa(&self, mut score: impl FnMut(&[f32]) -> Result<Vec<f64>>) -> Result<Vec<f32>> {
        let terms = self.basis.terms();
        let n = 3 * terms;
        let ball = self.ball();
        // AFNI defines Hbasis_parmax in double with four decimal places.
        let bound = (f64::from(self.bound()) * 10000.).round() / 10000.;
        let physical = |x: &[f64], output: bool| {
            let mut v = x.to_vec();
            constrain(&mut v, ball, output);
            let mut c = vec![0.; n];
            for (i, u) in v.into_iter().enumerate() {
                c[3 * (i % terms) + i / terms] =
                    (-bound + 2. * bound * u) as f32 * self.radii[i / terms];
            }
            c
        };
        let mut eval = |xs: &[Vector]| {
            let coeff: Vec<_> = xs.iter().flat_map(|x| physical(x, false)).collect();
            let f = score(&coeff)?;
            if f.len() != xs.len() || !f.iter().all(|x| x.is_finite()) {
                return Err(invalid("invalid NEWUOA scores"));
            }
            Ok(f)
        };
        let (mut x, retry) = run(vec![0.5; n], START * 0.009, &mut eval)?;
        if retry {
            constrain(&mut x, ball, true);
            let (v, failed) = run(x, START * 0.09, &mut eval)?;
            if failed {
                return Ok(vec![0.; n]);
            }
            x = v;
        }
        Ok(physical(&x, true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qwarp::{Basis, LocalPatch};

    #[test]
    fn angle_zero_uses_the_supplied_biglag_value() {
        // At angle zero the grouped polynomial rounds to zero. The
        // original TAUBEG sum retains the small residual instead.
        let (a, b, u) = (1., -1., 2.0_f64.powi(-55));
        assert_eq!(a + (b + u), 0.);
        let angle = rotate(true, a + b + u, |co, _| if co < 0. { u * 0.5 } else { 0. });
        assert_eq!(angle, (1., 0.));
    }

    #[test]
    fn matches_afni_coupled_quadratic() -> Result<()> {
        // AFNI powell_newuoa.c newuoa_, n=12, npt=14, maxfun=127,
        // -ffp-contract=off. Check the path as well as the minimum.
        let mut trace = vec![];
        let (result, retry) = run(vec![0.5; 12], START * 0.009, &mut |xs| {
            Ok(xs
                .iter()
                .map(|x| {
                    trace.push(x.clone());
                    (0..12)
                        .map(|i| {
                            let d = x[i] - 0.45 - 0.015 * i as f64;
                            let e = x[i] - x[(i + 1) % 12];
                            d * d + 0.125 * e * e
                        })
                        .sum()
                })
                .collect())
        })?;
        assert!(!retry);
        assert_eq!(trace.len(), 94);
        for (call, axis, expected) in [
            (15, 0, 0.471368590004287),
            (32, 5, 0.505477509712884),
            (60, 11, 0.596958093687903),
        ] {
            assert!((trace[call - 1][axis] - expected).abs() < 1e-8);
        }
        let expected = [
            0.465653615345129,
            0.466311150016725,
            0.479291326374061,
            0.494999893213151,
            0.509904890845083,
            0.524841986324363,
            0.540035073901921,
            0.555083120243142,
            0.570172052719990,
            0.584310909450343,
            0.598451056878690,
            0.598537967559427,
        ];
        assert!(distance(&result, &expected).sqrt() < 1e-7);
        Ok(())
    }

    #[test]
    fn axis_order_and_malformed_scores() -> Result<()> {
        let grid = LocalPatch {
            level: 1,
            lower: [1; 3],
            widths: [111, 139, 113],
        }
        .grid();
        let mut first = true;
        let c = grid.newuoa(|batch| {
            if first {
                first = false;
                assert_eq!(batch.len(), 14 * 12);
                assert_eq!(batch[12], 0.0280386f32 * 55.5);
                assert_eq!(batch[24 + 3], batch[12]);
                assert_eq!(batch[5 * 12 + 1], 0.0280386f32 * 69.5);
                assert_eq!(batch[13 * 12], -batch[12]);
            }
            Ok(vec![1.; batch.len() / 12])
        })?;
        assert_eq!(c, vec![0.; 12]);
        assert!(grid.newuoa(|_| Ok(vec![])).is_err());
        assert!(grid.newuoa(|_| Ok(vec![f64::NAN; 14])).is_err());
        Ok(())
    }

    #[test]
    fn global_newuoa_keeps_all_candidates_feasible() -> Result<()> {
        let mut grid = LocalPatch {
            level: 1,
            lower: [1; 3],
            widths: [29, 31, 33],
        }
        .grid();
        grid.global = true;
        for basis in [
            Basis::Sinc,
            Basis::CubicLite,
            Basis::Cubic,
            Basis::QuinticLite,
            Basis::Quintic,
        ] {
            grid.basis = basis;
            let n = basis.terms() * 3;
            let mut calls = 0;
            let c = grid.newuoa(|batch| {
                Ok(batch
                    .chunks_exact(n)
                    .map(|c| {
                        calls += 1;
                        assert!(grid.valid(c));
                        c.iter().map(|&v| (f64::from(v) - 1.).powi(2)).sum()
                    })
                    .collect())
            })?;
            assert!(grid.valid(&c) && c[0] > 0.);
            assert!((n + 2..=8 * n + 31).contains(&calls));
        }
        Ok(())
    }
}

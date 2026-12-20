//! High-Fidelity 3D Aerospace, Naval & Architectural CAD Primitive Builder for TERRA-MCTL.
//! Provides smooth multi-segment fuselages, 3D cambered airfoil wings, Warren space-frame lattice trusses,
//! dual-blanket photovoltaic arrays, accordion thermal radiators, lofted ship hulls, paraboloid dishes,
//! curtain-wall skyscrapers, and hyperboloid natural-draft cooling towers.

use std::f32::consts::TAU;

use super::{EdgeKind, WireEdge};

pub(crate) struct MeshBuilder {
    pub verts: Vec<[f32; 3]>,
    pub edges: Vec<WireEdge>,
}

#[allow(dead_code)]
impl MeshBuilder {
    pub fn new() -> Self {
        Self {
            verts: Vec::with_capacity(512),
            edges: Vec::with_capacity(960),
        }
    }

    pub fn v(&mut self, x: f32, y: f32, z: f32) -> usize {
        let idx = self.verts.len();
        self.verts.push([x, y, z]);
        idx
    }

    pub fn edge(&mut self, a: usize, b: usize, kind: EdgeKind, normal: Option<[f32; 3]>) {
        if a != b {
            self.edges.push(WireEdge { a, b, kind, normal });
        }
    }

    pub fn seg(&mut self, p0: [f32; 3], p1: [f32; 3], kind: EdgeKind) {
        let a = self.v(p0[0], p0[1], p0[2]);
        let b = self.v(p1[0], p1[1], p1[2]);
        self.edge(a, b, kind, None);
    }

    pub fn seg_n(&mut self, p0: [f32; 3], p1: [f32; 3], kind: EdgeKind, normal: [f32; 3]) {
        let a = self.v(p0[0], p0[1], p0[2]);
        let b = self.v(p1[0], p1[1], p1[2]);
        self.edge(a, b, kind, Some(normal));
    }

    /// Adds a closed polyline loop and optional shared outward normal.
    pub fn loop_pts(&mut self, pts: &[[f32; 3]], kind: EdgeKind, normal: Option<[f32; 3]>) -> Vec<usize> {
        let ids: Vec<usize> = pts.iter().map(|p| self.v(p[0], p[1], p[2])).collect();
        let n = ids.len();
        for i in 0..n {
            self.edge(ids[i], ids[(i + 1) % n], kind, normal);
        }
        ids
    }

    /// Adds an axis-aligned box centered at `(cx, cy, cz)` with dimensions `(lx, ly, lz)`.
    pub fn add_box(&mut self, cx: f32, cy: f32, cz: f32, lx: f32, ly: f32, lz: f32, kind: EdgeKind) {
        let hx = lx * 0.5;
        let hy = ly * 0.5;
        let hz = lz * 0.5;
        let bot = [
            self.v(cx - hx, cy - hy, cz - hz),
            self.v(cx + hx, cy - hy, cz - hz),
            self.v(cx + hx, cy - hy, cz + hz),
            self.v(cx - hx, cy - hy, cz + hz),
        ];
        let top = [
            self.v(cx - hx, cy + hy, cz - hz),
            self.v(cx + hx, cy + hy, cz - hz),
            self.v(cx + hx, cy + hy, cz + hz),
            self.v(cx - hx, cy + hy, cz + hz),
        ];
        let norms = [[0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0]];
        for i in 0..4 {
            let j = (i + 1) % 4;
            self.edge(bot[i], bot[j], kind, Some([norms[i][0], -0.4, norms[i][2]]));
            self.edge(top[i], top[j], kind, Some([norms[i][0], 0.4, norms[i][2]]));
            self.edge(bot[i], top[i], kind, Some(norms[i]));
        }
    }

    /// Architectural curtain-wall building mass with horizontal floor plates and vertical facade mullions.
    pub fn add_curtain_wall_box(
        &mut self,
        cx: f32,
        cy: f32,
        cz: f32,
        lx: f32,
        ly: f32,
        lz: f32,
        floors: usize,
        mullions_x: usize,
        mullions_z: usize,
        kind: EdgeKind,
    ) {
        self.add_box(cx, cy, cz, lx, ly, lz, kind);
        let hx = lx * 0.5;
        let hy = ly * 0.5;
        let hz = lz * 0.5;
        // Horizontal floor spandrel lines
        for f in 1..floors {
            let y = cy - hy + ly * (f as f32 / floors as f32);
            self.seg_n([cx - hx, y, cz + hz], [cx + hx, y, cz + hz], EdgeKind::Detail, [0.0, 0.0, 1.0]);
            self.seg_n([cx - hx, y, cz - hz], [cx + hx, y, cz - hz], EdgeKind::Detail, [0.0, 0.0, -1.0]);
            self.seg_n([cx + hx, y, cz - hz], [cx + hx, y, cz + hz], EdgeKind::Detail, [1.0, 0.0, 0.0]);
            self.seg_n([cx - hx, y, cz - hz], [cx - hx, y, cz + hz], EdgeKind::Detail, [-1.0, 0.0, 0.0]);
        }
        // Vertical facade mullions
        for m in 1..mullions_x {
            let x = cx - hx + lx * (m as f32 / mullions_x as f32);
            self.seg_n([x, cy - hy, cz + hz], [x, cy + hy, cz + hz], EdgeKind::Detail, [0.0, 0.0, 1.0]);
            self.seg_n([x, cy - hy, cz - hz], [x, cy + hy, cz - hz], EdgeKind::Detail, [0.0, 0.0, -1.0]);
        }
        for m in 1..mullions_z {
            let z = cz - hz + lz * (m as f32 / mullions_z as f32);
            self.seg_n([cx + hx, cy - hy, z], [cx + hx, cy + hy, z], EdgeKind::Detail, [1.0, 0.0, 0.0]);
            self.seg_n([cx - hx, cy - hy, z], [cx - hx, cy + hy, z], EdgeKind::Detail, [-1.0, 0.0, 0.0]);
        }
    }

    /// Adds a vertical cylinder / tapered frustum along +Y from `y0` to `y1`.
    pub fn add_vertical_frustum(
        &mut self,
        cx: f32,
        cz: f32,
        y0: f32,
        y1: f32,
        r0: f32,
        r1: f32,
        segs: usize,
        kind: EdgeKind,
        rib_step: usize,
    ) {
        let mut b = Vec::with_capacity(segs);
        let mut t = Vec::with_capacity(segs);
        for i in 0..segs {
            let a = (i as f32 / segs as f32) * TAU;
            let (ca, sa) = (a.cos(), a.sin());
            b.push(self.v(cx + r0 * ca, y0, cz + r0 * sa));
            t.push(self.v(cx + r1 * ca, y1, cz + r1 * sa));
        }
        for i in 0..segs {
            let j = (i + 1) % segs;
            let a = ((i as f32 + 0.5) / segs as f32) * TAU;
            let n = [a.cos(), 0.0, a.sin()];
            self.edge(b[i], b[j], kind, Some([n[0], -0.3, n[2]]));
            self.edge(t[i], t[j], kind, Some([n[0], 0.3, n[2]]));
            if i % rib_step.max(1) == 0 {
                let a0 = (i as f32 / segs as f32) * TAU;
                self.edge(b[i], t[i], EdgeKind::Structural, Some([a0.cos(), 0.0, a0.sin()]));
            }
        }
    }

    /// Adds a hemispherical/ellipsoidal dome atop `(cx, y_base, cz)` with radius `r` and height `h`.
    pub fn add_dome(&mut self, cx: f32, y_base: f32, cz: f32, r: f32, h: f32, segs: usize, rings: usize) {
        let mut prev_ring: Vec<usize> = (0..segs)
            .map(|i| {
                let a = (i as f32 / segs as f32) * TAU;
                self.v(cx + r * a.cos(), y_base, cz + r * a.sin())
            })
            .collect();
        for ring in 1..rings {
            let phi = (ring as f32 / rings as f32) * (TAU * 0.25);
            let rr = r * phi.cos();
            let yy = y_base + h * phi.sin();
            let cur_ring: Vec<usize> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU;
                    self.v(cx + rr * a.cos(), yy, cz + rr * a.sin())
                })
                .collect();
            for i in 0..segs {
                let j = (i + 1) % segs;
                let a = (i as f32 / segs as f32) * TAU;
                let n = [a.cos() * phi.cos(), phi.sin(), a.sin() * phi.cos()];
                self.edge(cur_ring[i], cur_ring[j], EdgeKind::Structural, Some(n));
                if i % 2 == 0 {
                    self.edge(prev_ring[i], cur_ring[i], EdgeKind::Silhouette, Some(n));
                }
            }
            prev_ring = cur_ring;
        }
        let apex = self.v(cx, y_base + h, cz);
        for (i, &vi) in prev_ring.iter().enumerate() {
            if i % 2 == 0 {
                let a = (i as f32 / segs as f32) * TAU;
                self.edge(vi, apex, EdgeKind::Silhouette, Some([a.cos() * 0.3, 0.95, a.sin() * 0.3]));
            }
        }
    }

    /// Exact hyperboloid natural-draft nuclear cooling tower with base air-intake V-columns.
    pub fn add_hyperboloid_tower(
        &mut self,
        cx: f32,
        cz: f32,
        y0: f32,
        height: f32,
        r_base: f32,
        segs: usize,
    ) {
        let throat_y = y0 + height * 0.74;
        let r_throat = r_base * 0.64;
        let b = (height * 0.74) / ((r_base / r_throat).powi(2) - 1.0).sqrt().max(0.2);
        let levels = 8usize;
        let skirt_y = y0 + height * 0.09;

        let mut rings: Vec<Vec<usize>> = Vec::with_capacity(levels + 1);
        for lv in 0..=levels {
            let t = lv as f32 / levels as f32;
            let y = skirt_y + t * (height - height * 0.09);
            let dy = (y - throat_y) / b;
            let r = r_throat * (1.0 + dy * dy).sqrt();
            let ring: Vec<usize> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU;
                    self.v(cx + r * a.cos(), y, cz + r * a.sin())
                })
                .collect();
            let ek = if lv == 0 || lv == levels {
                EdgeKind::Silhouette
            } else if lv == 6 {
                EdgeKind::Accent
            } else {
                EdgeKind::Detail
            };
            for i in 0..segs {
                let j = (i + 1) % segs;
                let a = ((i as f32 + 0.5) / segs as f32) * TAU;
                self.edge(ring[i], ring[j], ek, Some([a.cos(), 0.0, a.sin()]));
            }
            rings.push(ring);
        }

        for lv in 0..levels {
            for i in (0..segs).step_by(2) {
                let a = (i as f32 / segs as f32) * TAU;
                self.edge(
                    rings[lv][i],
                    rings[lv + 1][i],
                    EdgeKind::Silhouette,
                    Some([a.cos(), 0.0, a.sin()]),
                );
            }
        }

        let base_ring: Vec<usize> = (0..segs)
            .map(|i| {
                let a = (i as f32 / segs as f32) * TAU;
                self.v(cx + r_base * 1.03 * a.cos(), y0, cz + r_base * 1.03 * a.sin())
            })
            .collect();
        for i in 0..segs {
            let j = (i + 1) % segs;
            let a = (i as f32 / segs as f32) * TAU;
            self.edge(base_ring[i], rings[0][i], EdgeKind::Detail, Some([a.cos(), 0.0, a.sin()]));
            self.edge(base_ring[i], rings[0][j], EdgeKind::Detail, Some([a.cos(), 0.0, a.sin()]));
        }
    }

    /// Horizontal revolved fuselage/module/nacelle along X from slices `(x, y_center, ry, rz)`.
    pub fn add_x_tube(
        &mut self,
        stations: &[(f32, f32, f32, f32)],
        z_offset: f32,
        segs: usize,
        kind: EdgeKind,
    ) {
        let mut rings: Vec<Vec<usize>> = Vec::with_capacity(stations.len());
        for (si, &(x, yc, ry, rz)) in stations.iter().enumerate() {
            if ry <= 0.0005 && rz <= 0.0005 {
                let pt = self.v(x, yc, z_offset);
                rings.push(vec![pt; segs]);
            } else {
                let ring: Vec<usize> = (0..segs)
                    .map(|i| {
                        let a = (i as f32 / segs as f32) * TAU;
                        self.v(x, yc + ry * a.sin(), z_offset + rz * a.cos())
                    })
                    .collect();
                let ring_ek = if si == 0 || si + 1 == stations.len() {
                    EdgeKind::Structural
                } else {
                    EdgeKind::Detail
                };
                for i in 0..segs {
                    let j = (i + 1) % segs;
                    let a = ((i as f32 + 0.5) / segs as f32) * TAU;
                    self.edge(ring[i], ring[j], ring_ek, Some([0.0, a.sin(), a.cos()]));
                }
                rings.push(ring);
            }
        }
        let q1 = segs / 4;
        let q2 = segs / 2;
        let q3 = (3 * segs) / 4;
        for s in 0..rings.len().saturating_sub(1) {
            for i in 0..segs {
                let a = (i as f32 / segs as f32) * TAU;
                let ek = if i == 0 || i == q1 || i == q2 || i == q3 {
                    kind
                } else {
                    EdgeKind::Detail
                };
                self.edge(rings[s][i], rings[s + 1][i], ek, Some([0.0, a.sin(), a.cos()]));
            }
        }
    }

    /// Horizontal revolved cylindrical module along Z from slices `(z, y_center, rx, ry)` at `x_offset`.
    pub fn add_z_tube(
        &mut self,
        stations: &[(f32, f32, f32, f32)],
        x_offset: f32,
        segs: usize,
        kind: EdgeKind,
    ) {
        let mut rings: Vec<Vec<usize>> = Vec::with_capacity(stations.len());
        for (si, &(z, yc, rx, ry)) in stations.iter().enumerate() {
            if rx <= 0.0005 && ry <= 0.0005 {
                let pt = self.v(x_offset, yc, z);
                rings.push(vec![pt; segs]);
            } else {
                let ring: Vec<usize> = (0..segs)
                    .map(|i| {
                        let a = (i as f32 / segs as f32) * TAU;
                        self.v(x_offset + rx * a.cos(), yc + ry * a.sin(), z)
                    })
                    .collect();
                let ring_ek = if si == 0 || si + 1 == stations.len() {
                    EdgeKind::Structural
                } else {
                    EdgeKind::Detail
                };
                for i in 0..segs {
                    let j = (i + 1) % segs;
                    let a = ((i as f32 + 0.5) / segs as f32) * TAU;
                    self.edge(ring[i], ring[j], ring_ek, Some([a.cos(), a.sin(), 0.0]));
                }
                rings.push(ring);
            }
        }
        let q1 = segs / 4;
        let q2 = segs / 2;
        let q3 = (3 * segs) / 4;
        for s in 0..rings.len().saturating_sub(1) {
            for i in 0..segs {
                let a = (i as f32 / segs as f32) * TAU;
                let ek = if i == 0 || i == q1 || i == q2 || i == q3 {
                    kind
                } else {
                    EdgeKind::Detail
                };
                self.edge(rings[s][i], rings[s + 1][i], ek, Some([a.cos(), a.sin(), 0.0]));
            }
        }
    }

    /// True 3D 4-longeron Warren space-frame lattice truss beam along Z from `z0` to `z1`.
    pub fn add_truss_beam_z(
        &mut self,
        cx: f32,
        cy: f32,
        z0: f32,
        z1: f32,
        wx: f32,
        wy: f32,
        bays: usize,
        longeron_kind: EdgeKind,
        brace_kind: EdgeKind,
    ) {
        let hx = wx * 0.5;
        let hy = wy * 0.5;
        let bays = bays.max(1);
        let mut frames: Vec<[usize; 4]> = Vec::with_capacity(bays + 1);
        for i in 0..=bays {
            let z = z0 + (z1 - z0) * (i as f32 / bays as f32);
            let f = [
                self.v(cx - hx, cy - hy, z),
                self.v(cx + hx, cy - hy, z),
                self.v(cx + hx, cy + hy, z),
                self.v(cx - hx, cy + hy, z),
            ];
            for k in 0..4 {
                self.edge(f[k], f[(k + 1) % 4], EdgeKind::Structural, None);
            }
            frames.push(f);
        }
        for i in 0..bays {
            let a = frames[i];
            let c = frames[i + 1];
            for k in 0..4 {
                self.edge(a[k], c[k], longeron_kind, None);
                let kn = (k + 1) % 4;
                // Alternating Warren diagonal cross-bracing on all 4 faces
                if (i + k) % 2 == 0 {
                    self.edge(a[k], c[kn], brace_kind, None);
                } else {
                    self.edge(a[kn], c[k], brace_kind, None);
                }
            }
        }
    }

    /// Vertical 4-leg tapered lattice tower along Y (launch umbilical towers, radar/telecom masts).
    pub fn add_lattice_tower_y(
        &mut self,
        cx: f32,
        cz: f32,
        y0: f32,
        y1: f32,
        w0: f32,
        w1: f32,
        bays: usize,
        kind: EdgeKind,
    ) {
        let bays = bays.max(1);
        let mut frames: Vec<[usize; 4]> = Vec::with_capacity(bays + 1);
        for i in 0..=bays {
            let t = i as f32 / bays as f32;
            let y = y0 + (y1 - y0) * t;
            let h = (w0 + (w1 - w0) * t) * 0.5;
            let f = [
                self.v(cx - h, y, cz - h),
                self.v(cx + h, y, cz - h),
                self.v(cx + h, y, cz + h),
                self.v(cx - h, y, cz + h),
            ];
            for k in 0..4 {
                self.edge(f[k], f[(k + 1) % 4], EdgeKind::Detail, None);
            }
            frames.push(f);
        }
        for i in 0..bays {
            let a = frames[i];
            let c = frames[i + 1];
            for k in 0..4 {
                self.edge(a[k], c[k], kind, None);
                let kn = (k + 1) % 4;
                if i % 2 == 0 {
                    self.edge(a[k], c[kn], EdgeKind::Detail, None);
                } else {
                    self.edge(a[kn], c[k], EdgeKind::Detail, None);
                }
            }
        }
    }

    /// Dual-blanket spacecraft solar array wing (e.g. ISS SAW / iROSA) extending along `±Y` from `y0` to `y1`,
    /// canted at `roll_rad` around Z so arrays catch realistic orbital sun angle!
    pub fn add_solar_wing_y(
        &mut self,
        cx: f32,
        cz: f32,
        y0: f32,
        y1: f32,
        blanket_w: f32,
        gap_w: f32,
        bays: usize,
        roll_rad: f32,
        with_irosa: bool,
    ) {
        let (sr, cr) = roll_rad.sin_cos();
        let pt = |local_x: f32, y: f32, local_z: f32| -> [f32; 3] {
            // Rotate local_x & local_z slightly around Y for orbital beta tracking angle
            [
                cx + local_x * cr - local_z * sr,
                y,
                cz + local_x * sr + local_z * cr,
            ]
        };

        // Central deployable coilable truss mast between the two blankets
        self.seg(pt(0.0, y0, 0.0), pt(0.0, y1, 0.0), EdgeKind::Silhouette);
        // Spreader bar at tip & canister housing at root
        let half_tot = gap_w * 0.5 + blanket_w;
        self.seg(pt(-half_tot, y0, 0.0), pt(half_tot, y0, 0.0), EdgeKind::Structural);
        self.seg(pt(-half_tot, y1, 0.0), pt(half_tot, y1, 0.0), EdgeKind::Structural);

        for side in [-1.0_f32, 1.0_f32] {
            let x_in = side * (gap_w * 0.5);
            let x_out = side * half_tot;
            let corners = [
                pt(x_in, y0, 0.0),
                pt(x_out, y0, 0.0),
                pt(x_out, y1, 0.0),
                pt(x_in, y1, 0.0),
            ];
            self.loop_pts(&corners, EdgeKind::Accent, None);
            // Photovoltaic cell-panel bay dividers
            for k in 1..bays {
                let yk = y0 + (y1 - y0) * (k as f32 / bays as f32);
                self.seg(pt(x_in, yk, 0.0), pt(x_out, yk, 0.0), EdgeKind::Detail);
            }
            // Longitudinal cell stringer down blanket center
            let x_mid = (x_in + x_out) * 0.5;
            self.seg(pt(x_mid, y0, 0.0), pt(x_mid, y1, 0.0), EdgeKind::Detail);
        }

        // Optional iROSA (ISS Roll-Out Solar Array) compact high-efficiency overlay blanket!
        if with_irosa {
            let iy0 = y0 + (y1 - y0) * 0.06;
            let iy1 = y0 + (y1 - y0) * 0.62;
            let iw = half_tot * 0.78;
            let irosa = [
                pt(-iw, iy0, 0.010),
                pt(iw, iy0, 0.010),
                pt(iw, iy1, 0.010),
                pt(-iw, iy1, 0.010),
            ];
            self.loop_pts(&irosa, EdgeKind::Silhouette, None);
        }
    }

    /// Dual-blanket ISS Solar Array Wing (SAW) mounted on a SARJ rotary joint:
    /// extends along `±dir` in the X-Y orbital plane at `sarj_pitch_rad` off horizontal
    /// (authentic NASA orbital sun-tracking attitude, e.g. 22° off X-Z plane!), with
    /// central coilable truss mast, crisp photovoltaic bay dividers, and optional iROSA overlay.
    pub fn add_solar_wing_sarj(
        &mut self,
        cx: f32,
        cy: f32,
        cz: f32,
        r0: f32,
        r1: f32,
        blanket_w: f32,
        gap_w: f32,
        bays: usize,
        sarj_pitch_rad: f32,
        beta_tilt_rad: f32,
        with_irosa: bool,
    ) {
        // Primary wing span axis in X-Y plane (0 rad = pure +X horizontal, PI/2 = +Y vertical)
        let (sp, cp) = sarj_pitch_rad.sin_cos();
        let (sb, cb) = beta_tilt_rad.sin_cos();
        // Local frame: u = along wing length, v = across wing width (Z with beta tilt), w = normal to blanket
        let pt = |u: f32, v: f32, w: f32| -> [f32; 3] {
            // Normal to span axis in X-Y plane is (-sp, cp, 0)
            let nx = -sp;
            let ny = cp;
            // Apply beta roll around span axis u to (v along Z, w along N)
            let zv = v * cb - w * sb;
            let nw = v * sb + w * cb;
            [
                cx + u * cp + nw * nx,
                cy + u * sp + nw * ny,
                cz + zv,
            ]
        };

        // Central deployable coilable truss mast
        self.seg(pt(r0, 0.0, 0.0), pt(r1, 0.0, 0.0), EdgeKind::Silhouette);
        // Root canister bar & tip tension spreader bar
        let half_tot = gap_w * 0.5 + blanket_w;
        self.seg(pt(r0, -half_tot, 0.0), pt(r0, half_tot, 0.0), EdgeKind::Structural);
        self.seg(pt(r1, -half_tot, 0.0), pt(r1, half_tot, 0.0), EdgeKind::Structural);

        for side in [-1.0_f32, 1.0_f32] {
            let v_in = side * (gap_w * 0.5);
            let v_out = side * half_tot;
            let corners = [
                pt(r0, v_in, 0.0),
                pt(r0, v_out, 0.0),
                pt(r1, v_out, 0.0),
                pt(r1, v_in, 0.0),
            ];
            self.loop_pts(&corners, EdgeKind::Accent, None);
            // Crisp photovoltaic bay dividers
            for k in 1..bays {
                let uk = r0 + (r1 - r0) * (k as f32 / bays as f32);
                self.seg(pt(uk, v_in, 0.0), pt(uk, v_out, 0.0), EdgeKind::Detail);
            }
            // Center blanket longitudinal hinge rib
            let v_mid = (v_in + v_out) * 0.5;
            self.seg(pt(r0, v_mid, 0.0), pt(r1, v_mid, 0.0), EdgeKind::Detail);
        }

        // Optional iROSA (ISS Roll-Out Solar Array) high-efficiency overlay blanket
        if with_irosa {
            let iu0 = r0 + (r1 - r0) * 0.06;
            let iu1 = r0 + (r1 - r0) * 0.58;
            let iw = half_tot * 0.78;
            let irosa = [
                pt(iu0, -iw, 0.011),
                pt(iu0, iw, 0.011),
                pt(iu1, iw, 0.011),
                pt(iu1, -iw, 0.011),
            ];
            self.loop_pts(&irosa, EdgeKind::Silhouette, None);
        }
    }

    /// Accordion-folded spacecraft thermal control radiator panel extending aft along `-X`.
    pub fn add_radiator_panel_x(
        &mut self,
        x0: f32,
        x1: f32,
        cy: f32,
        cz: f32,
        width_z: f32,
        panels: usize,
    ) {
        let hz = width_z * 0.5;
        let corners = [
            [x0, cy, cz - hz],
            [x1, cy, cz - hz],
            [x1, cy, cz + hz],
            [x0, cy, cz + hz],
        ];
        self.loop_pts(&corners, EdgeKind::Structural, Some([0.0, 1.0, 0.0]));
        self.seg([x0, cy, cz], [x1, cy, cz], EdgeKind::Detail);
        for k in 1..panels {
            let xk = x0 + (x1 - x0) * (k as f32 / panels as f32);
            self.seg([xk, cy, cz - hz], [xk, cy, cz + hz], EdgeKind::Detail);
        }
    }

    /// True 3D cambered swept airfoil wing pair (upper + lower skin, leading/trailing edges,
    /// multiple spanwise ribs, flap-track fairings, and blended/sharklet/raked winglets).
    #[allow(clippy::too_many_arguments)]
    pub fn add_swept_wings(
        &mut self,
        x_root_le: f32,
        x_root_te: f32,
        y_root: f32,
        half_span: f32,
        x_tip_le: f32,
        x_tip_te: f32,
        y_tip: f32,
        winglet_h: f32,
    ) {
        let root_thick = ((x_root_le - x_root_te).abs() * 0.13).clamp(0.010, 0.032);
        let tip_thick = (root_thick * 0.38).max(0.004);
        let rib_fracs = [0.0_f32, 0.28, 0.56, 0.80, 1.0];

        for side in [-1.0_f32, 1.0_f32] {
            let z0 = side * 0.042;
            let zt = side * half_span;
            let mut le_ids = Vec::with_capacity(rib_fracs.len());
            let mut te_ids = Vec::with_capacity(rib_fracs.len());
            let mut up_ids = Vec::with_capacity(rib_fracs.len());
            let mut lo_ids = Vec::with_capacity(rib_fracs.len());

            for &f in &rib_fracs {
                let z = z0 + (zt - z0) * f;
                let xl = x_root_le + (x_tip_le - x_root_le) * f;
                let xt = x_root_te + (x_tip_te - x_root_te) * f;
                // Subtle wing flex curve for realistic upward dihedral bow
                let y = y_root + (y_tip - y_root) * (f * 0.72 + f * f * 0.28);
                let th = root_thick + (tip_thick - root_thick) * f;
                let xm = xl * 0.65 + xt * 0.35; // max airfoil camber at 35% chord

                let vle = self.v(xl, y, z);
                let vte = self.v(xt, y, z);
                let vup = self.v(xm, y + th * 0.65, z);
                let vlo = self.v(xm, y - th * 0.35, z);

                // Airfoil chord rib section
                if f > 0.05 && f < 0.99 {
                    self.edge(vle, vup, EdgeKind::Detail, Some([0.0, 1.0, 0.0]));
                    self.edge(vup, vte, EdgeKind::Detail, Some([0.0, 1.0, 0.0]));
                    self.edge(vle, vlo, EdgeKind::Detail, Some([0.0, -1.0, 0.0]));
                    self.edge(vlo, vte, EdgeKind::Detail, Some([0.0, -1.0, 0.0]));
                }
                le_ids.push(vle);
                te_ids.push(vte);
                up_ids.push(vup);
                lo_ids.push(vlo);
            }

            for i in 0..rib_fracs.len() - 1 {
                self.edge(le_ids[i], le_ids[i + 1], EdgeKind::Silhouette, Some([0.4, 0.9, 0.0]));
                self.edge(te_ids[i], te_ids[i + 1], EdgeKind::Silhouette, Some([-0.4, 0.9, 0.0]));
                self.edge(up_ids[i], up_ids[i + 1], EdgeKind::Structural, Some([0.0, 1.0, 0.0]));
                self.edge(lo_ids[i], lo_ids[i + 1], EdgeKind::Detail, Some([0.0, -1.0, 0.0]));
            }
            // Tip airfoil closure
            let last = rib_fracs.len() - 1;
            self.edge(le_ids[last], up_ids[last], EdgeKind::Silhouette, Some([0.0, 0.5, side]));
            self.edge(up_ids[last], te_ids[last], EdgeKind::Silhouette, Some([0.0, 0.5, side]));
            self.edge(le_ids[last], te_ids[last], EdgeKind::Silhouette, Some([0.0, 0.0, side]));

            // Blended winglet / sharklet if requested
            if winglet_h > 0.005 {
                let wl_le = self.v(x_tip_le - winglet_h * 0.42, y_tip + winglet_h, zt * 1.028);
                let wl_te = self.v(x_tip_te - winglet_h * 0.14, y_tip + winglet_h * 0.92, zt * 1.028);
                self.edge(le_ids[last], wl_le, EdgeKind::Silhouette, Some([0.0, 0.3, side]));
                self.edge(te_ids[last], wl_te, EdgeKind::Silhouette, Some([0.0, 0.3, side]));
                self.edge(wl_le, wl_te, EdgeKind::Silhouette, Some([0.0, 0.8, side]));
                self.edge(up_ids[last], wl_le, EdgeKind::Detail, Some([0.0, 0.4, side]));
            }
        }
    }

    /// Crisp 3D faceted cockpit windshield frame on aircraft nose.
    pub fn add_cockpit_windows(&mut self, x_front: f32, x_back: f32, y_bot: f32, y_top: f32, half_w: f32) {
        let cf = self.v(x_front, y_bot, 0.0);
        let ct = self.v(x_front - (x_front - x_back) * 0.35, y_top, 0.0);
        self.edge(cf, ct, EdgeKind::Accent, Some([0.8, 0.6, 0.0]));
        for side in [-1.0_f32, 1.0_f32] {
            let s1b = self.v(x_front - (x_front - x_back) * 0.45, y_bot + (y_top - y_bot) * 0.08, side * half_w * 0.72);
            let s1t = self.v(x_front - (x_front - x_back) * 0.52, y_top, side * half_w * 0.64);
            let s2b = self.v(x_back, y_bot + (y_top - y_bot) * 0.14, side * half_w);
            let s2t = self.v(x_back, y_top * 0.98, side * half_w * 0.86);
            self.edge(cf, s1b, EdgeKind::Accent, Some([0.5, 0.5, side * 0.7]));
            self.edge(ct, s1t, EdgeKind::Accent, Some([0.5, 0.6, side * 0.6]));
            self.edge(s1b, s1t, EdgeKind::Accent, Some([0.3, 0.4, side * 0.8]));
            self.edge(s1b, s2b, EdgeKind::Accent, Some([0.0, 0.3, side]));
            self.edge(s1t, s2t, EdgeKind::Accent, Some([0.0, 0.5, side]));
            self.edge(s2b, s2t, EdgeKind::Accent, Some([0.0, 0.3, side]));
        }
    }

    /// High-fidelity vertical fin + horizontal tailplane with thickness, rudder/elevator hinge lines & dorsal fillet.
    #[allow(clippy::too_many_arguments)]
    pub fn add_tail(
        &mut self,
        x_fin_le: f32,
        x_fin_te: f32,
        y_base: f32,
        fin_h: f32,
        fin_tip_sweep: f32,
        tail_half_span: f32,
        t_tail: bool,
        dorsal_fillet: bool,
    ) {
        let b_le = self.v(x_fin_le, y_base, 0.0);
        let b_te = self.v(x_fin_te, y_base, 0.0);
        let t_le = self.v(x_fin_le - fin_tip_sweep, y_base + fin_h, 0.0);
        let t_te = self.v(x_fin_te - fin_tip_sweep * 0.35, y_base + fin_h, 0.0);
        if dorsal_fillet {
            let df = self.v(x_fin_le + 0.085, y_base, 0.0);
            let kink = self.v(x_fin_le - fin_tip_sweep * 0.22, y_base + fin_h * 0.25, 0.0);
            self.edge(df, kink, EdgeKind::Silhouette, None);
            self.edge(kink, t_le, EdgeKind::Silhouette, None);
        } else {
            self.edge(b_le, t_le, EdgeKind::Silhouette, None);
        }
        self.edge(b_te, t_te, EdgeKind::Silhouette, None);
        self.edge(t_le, t_te, EdgeKind::Silhouette, None);
        // Rudder hinge + mid-fin spar
        let r_b = self.v(x_fin_te + (x_fin_le - x_fin_te) * 0.28, y_base, 0.0);
        let r_t = self.v(
            x_fin_te - fin_tip_sweep * 0.35
                + ((x_fin_le - fin_tip_sweep) - (x_fin_te - fin_tip_sweep * 0.35)) * 0.28,
            y_base + fin_h,
            0.0,
        );
        self.edge(r_b, r_t, EdgeKind::Detail, None);
        let mid_le = self.v(x_fin_le - fin_tip_sweep * 0.5, y_base + fin_h * 0.5, 0.0);
        let mid_te = self.v(x_fin_te - fin_tip_sweep * 0.175, y_base + fin_h * 0.5, 0.0);
        self.edge(mid_le, mid_te, EdgeKind::Detail, None);

        if tail_half_span > 0.01 {
            let y_hs = if t_tail { y_base + fin_h * 0.96 } else { y_base + 0.01 };
            let x_hs_le = if t_tail { x_fin_le - fin_tip_sweep * 0.90 } else { x_fin_le - 0.02 };
            let x_hs_te = if t_tail { x_fin_te - fin_tip_sweep * 0.32 } else { x_fin_te };
            for side in [-1.0_f32, 1.0_f32] {
                let h0 = self.v(x_hs_le, y_hs, 0.0);
                let h1 = self.v(x_hs_te, y_hs, 0.0);
                let h2 = self.v(x_hs_le - tail_half_span * 0.44, y_hs + 0.018, side * tail_half_span);
                let h3 = self.v(x_hs_te - tail_half_span * 0.12, y_hs + 0.018, side * tail_half_span);
                self.edge(h0, h2, EdgeKind::Silhouette, Some([0.0, 1.0, 0.0]));
                self.edge(h1, h3, EdgeKind::Silhouette, Some([0.0, 1.0, 0.0]));
                self.edge(h2, h3, EdgeKind::Silhouette, Some([0.0, 0.5, side]));
                // Elevator hinge line
                let e0 = self.v(x_hs_te + (x_hs_le - x_hs_te) * 0.32, y_hs, 0.0);
                let e1 = self.v(
                    (x_hs_te - tail_half_span * 0.12)
                        + ((x_hs_le - tail_half_span * 0.44) - (x_hs_te - tail_half_span * 0.12)) * 0.32,
                    y_hs + 0.018,
                    side * tail_half_span,
                );
                self.edge(e0, e1, EdgeKind::Detail, Some([0.0, 1.0, 0.0]));
            }
        }
    }

    /// Detailed 10-segment turbofan engine nacelle with intake highlight, exhaust cone, and under-wing pylon!
    pub fn add_nacelle(&mut self, x_front: f32, x_back: f32, yc: f32, zc: f32, r: f32) {
        let len = (x_front - x_back).abs();
        let x_mid = x_front - len * 0.45;
        let x_core = x_back - len * 0.22;
        self.add_x_tube(
            &[
                (x_front, yc, r * 0.88, r * 0.88),
                (x_mid, yc, r * 1.02, r * 1.02),
                (x_back, yc, r * 0.74, r * 0.74),
                (x_core, yc, r * 0.40, r * 0.40),
                (x_core - len * 0.12, yc, 0.0, 0.0),
            ],
            zc,
            10,
            EdgeKind::Structural,
        );
        // Intake fan ring + spinner cross
        let fan_x = x_front - len * 0.08;
        self.seg([fan_x, yc - r * 0.72, zc], [fan_x, yc + r * 0.72, zc], EdgeKind::Accent);
        self.seg([fan_x, yc, zc - r * 0.72], [fan_x, yc, zc + r * 0.72], EdgeKind::Accent);
        // Aerodynamic pylon connecting nacelle upward to wing
        self.seg([x_mid + len * 0.2, yc + r, zc], [x_back - len * 0.15, yc + r * 1.85, zc], EdgeKind::Detail);
        self.seg([x_back, yc + r * 0.72, zc], [x_back - len * 0.2, yc + r * 1.85, zc], EdgeKind::Detail);
    }

    /// Parabolic radio/radar/DSN dish facing `(0, +1, 0)` or tilted by `tilt_x` around Z.
    pub fn add_parabolic_dish(
        &mut self,
        cx: f32,
        cy: f32,
        cz: f32,
        radius: f32,
        depth: f32,
        tilt_rad: f32,
        segs: usize,
    ) {
        let (st, ct) = tilt_rad.sin_cos();
        let xf = |lx: f32, ly: f32, lz: f32| -> [f32; 3] {
            // Tilt dish from +Y toward +X by `tilt_rad`
            let rx = lx * ct + ly * st;
            let ry = -lx * st + ly * ct;
            [cx + rx, cy + ry, cz + lz]
        };

        let center = self.v(cx, cy, cz);
        let mut prev_ring: Vec<usize> = Vec::new();
        for ring in 1..=3usize {
            let f = ring as f32 / 3.0;
            let rr = radius * f;
            let yy = depth * f * f;
            let cur: Vec<usize> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU;
                    let p = xf(rr * a.cos(), yy, rr * a.sin());
                    self.v(p[0], p[1], p[2])
                })
                .collect();
            let ek = if ring == 3 { EdgeKind::Silhouette } else { EdgeKind::Detail };
            for i in 0..segs {
                let j = (i + 1) % segs;
                self.edge(cur[i], cur[j], ek, None);
                if ring == 1 {
                    if i % 2 == 0 {
                        self.edge(center, cur[i], EdgeKind::Structural, None);
                    }
                } else if i % 2 == 0 {
                    self.edge(prev_ring[i], cur[i], EdgeKind::Structural, None);
                }
            }
            prev_ring = cur;
        }

        // Quadripod feed-horn legs + subreflector ring
        let feed_p = xf(0.0, depth + radius * 0.48, 0.0);
        let feed = self.v(feed_p[0], feed_p[1], feed_p[2]);
        for q in 0..4 {
            let a = (q as f32 / 4.0) * TAU + 0.35;
            let base = xf(radius * 0.68 * a.cos(), depth * 0.46, radius * 0.68 * a.sin());
            let bi = self.v(base[0], base[1], base[2]);
            self.edge(bi, feed, EdgeKind::Accent, None);
        }
        let sub_pts: Vec<[f32; 3]> = (0..8)
            .map(|i| {
                let a = (i as f32 / 8.0) * TAU;
                xf(radius * 0.14 * a.cos(), depth + radius * 0.48, radius * 0.14 * a.sin())
            })
            .collect();
        self.loop_pts(&sub_pts, EdgeKind::Accent, None);
    }

    pub fn add_sphere(&mut self, cx: f32, cy: f32, cz: f32, r: f32, segs: usize, kind: EdgeKind) {
        for ring_i in [-0.62_f32, -0.28, 0.0, 0.28, 0.62] {
            let y = cy + r * ring_i;
            let rr = r * (1.0 - ring_i * ring_i).sqrt();
            let pts: Vec<[f32; 3]> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU;
                    [cx + rr * a.cos(), y, cz + rr * a.sin()]
                })
                .collect();
            self.loop_pts(&pts, if ring_i == 0.0 { kind } else { EdgeKind::Detail }, None);
        }
        for m in 0..4 {
            let ang = (m as f32 / 4.0) * std::f32::consts::PI;
            let (sa, ca) = ang.sin_cos();
            let pts: Vec<[f32; 3]> = (0..segs)
                .map(|i| {
                    let a = (i as f32 / segs as f32) * TAU;
                    [cx + r * a.cos() * ca, cy + r * a.sin(), cz + r * a.cos() * sa]
                })
                .collect();
            self.loop_pts(&pts, if m < 2 { kind } else { EdgeKind::Detail }, None);
        }
    }

    pub fn add_prop_disc(&mut self, x: f32, yc: f32, zc: f32, r: f32) {
        let pts: Vec<[f32; 3]> = (0..12)
            .map(|i| {
                let a = (i as f32 / 12.0) * TAU;
                [x, yc + r * a.sin(), zc + r * a.cos()]
            })
            .collect();
        self.loop_pts(&pts, EdgeKind::Detail, None);
        // 4 sculpted prop blades
        for k in 0..4 {
            let a = (k as f32 / 4.0) * TAU + 0.35;
            self.seg(
                [x, yc, zc],
                [x, yc + r * a.sin(), zc + r * a.cos()],
                EdgeKind::Accent,
            );
        }
    }

    /// Smooth multi-station lofted ship hull with bulbous bow, sheer line, bilge chine, and transom stern.
    /// `stations`: `(x, y_deck, y_keel, half_beam_deck, half_beam_bilge)` ordered from bow (+X) to stern (-X).
    pub fn add_ship_hull_loft(
        &mut self,
        stations: &[(f32, f32, f32, f32, f32)],
        with_bulbous_bow: bool,
    ) {
        let mut deck_p = Vec::with_capacity(stations.len());
        let mut deck_s = Vec::with_capacity(stations.len());
        let mut bilge_p = Vec::with_capacity(stations.len());
        let mut bilge_s = Vec::with_capacity(stations.len());
        let mut keel_ids = Vec::with_capacity(stations.len());

        for (i, &(x, yd, yk, bd, bb)) in stations.iter().enumerate() {
            let yb = yk + (yd - yk) * 0.28;
            let k = self.v(x, yk, 0.0);
            let dp = self.v(x, yd, bd);
            let ds = self.v(x, yd, -bd);
            let bp = self.v(x, yb, bb);
            let bs = self.v(x, yb, -bb);

            let ek_rib = if i == 0 || i + 1 == stations.len() {
                EdgeKind::Silhouette
            } else {
                EdgeKind::Detail
            };
            // Transverse hull frame ribs
            self.edge(dp, bp, ek_rib, Some([0.0, 0.0, 1.0]));
            self.edge(bp, k, ek_rib, Some([0.0, -0.5, 0.8]));
            self.edge(ds, bs, ek_rib, Some([0.0, 0.0, -1.0]));
            self.edge(bs, k, ek_rib, Some([0.0, -0.5, -0.8]));
            if i + 1 == stations.len() && bd > 0.005 {
                // Transom stern closure
                self.edge(dp, ds, EdgeKind::Silhouette, Some([-1.0, 0.2, 0.0]));
                self.edge(bp, bs, EdgeKind::Structural, Some([-1.0, -0.2, 0.0]));
            }
            deck_p.push(dp);
            deck_s.push(ds);
            bilge_p.push(bp);
            bilge_s.push(bs);
            keel_ids.push(k);
        }

        // Longitudinal sheer, bilge chine & keel strakes
        for i in 0..stations.len().saturating_sub(1) {
            self.edge(deck_p[i], deck_p[i + 1], EdgeKind::Silhouette, Some([0.0, 0.4, 0.9]));
            self.edge(deck_s[i], deck_s[i + 1], EdgeKind::Silhouette, Some([0.0, 0.4, -0.9]));
            self.edge(bilge_p[i], bilge_p[i + 1], EdgeKind::Structural, Some([0.0, -0.3, 0.9]));
            self.edge(bilge_s[i], bilge_s[i + 1], EdgeKind::Structural, Some([0.0, -0.3, -0.9]));
            self.edge(keel_ids[i], keel_ids[i + 1], EdgeKind::Structural, Some([0.0, -1.0, 0.0]));
        }

        if with_bulbous_bow {
            if let Some(&(x0, _, yk0, _, _)) = stations.first() {
                let r = 0.020;
                self.add_x_tube(
                    &[
                        (x0 + 0.032, yk0 + r * 0.9, 0.0, 0.0),
                        (x0 + 0.015, yk0 + r * 0.9, r * 0.95, r * 0.85),
                        (x0 - 0.025, yk0 + r * 0.9, r * 0.85, r * 0.75),
                    ],
                    0.0,
                    8,
                    EdgeKind::Structural,
                );
            }
        }
    }
}

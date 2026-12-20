//! 3D Perlin noise. The wallpaper uses the third axis for time.

pub struct Perlin {
    perm: [u8; 512],
    gradients: [[f32; 3]; 256],
}

impl Perlin {
    pub fn new(seed: u64) -> Self {
        // SplitMix64: enough to shuffle a table, with no extra dependency.
        let mut state = seed;
        let mut random = move || {
            state = state.wrapping_add(0x9e3779b97f4a7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
            z ^ (z >> 31)
        };

        let mut table: [u8; 256] = std::array::from_fn(|i| i as u8);
        for i in (1..256).rev() {
            table.swap(i, (random() % (i as u64 + 1)) as usize);
        }
        // Unit vectors spread evenly over a sphere.
        let gradients = std::array::from_fn(|i| {
            let z = 1.0 - (2.0 * i as f32 + 1.0) / 256.0;
            let r = (1.0 - z * z).sqrt();
            let angle = i as f32 * 2.399963; // golden angle
            [r * angle.cos(), r * angle.sin(), z]
        });
        Perlin {
            perm: std::array::from_fn(|i| table[i & 255]),
            gradients,
        }
    }

    pub fn noise(&self, x: f32, y: f32, z: f32) -> f32 {
        let cell = [x.floor(), y.floor(), z.floor()];
        let [xi, yi, zi] = cell.map(|c| (c as i64 & 255) as usize);
        let (x, y, z) = (x - cell[0], y - cell[1], z - cell[2]);
        let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        let lerp = |a: f32, b: f32, t: f32| a + t * (b - a);
        let p = &self.perm;
        let corner = |dx: usize, dy: usize, dz: usize| {
            let hash = p[p[p[xi + dx] as usize + yi + dy] as usize + zi + dz];
            let g = self.gradients[hash as usize];
            g[0] * (x - dx as f32) + g[1] * (y - dy as f32) + g[2] * (z - dz as f32)
        };
        let (u, v, w) = (fade(x), fade(y), fade(z));
        let face = |dz| {
            lerp(
                lerp(corner(0, 0, dz), corner(1, 0, dz), u),
                lerp(corner(0, 1, dz), corner(1, 1, dz), u),
                v,
            )
        };
        lerp(face(0), face(1), w)
    }

    /// Four octaves, each twice as fine and half as strong.
    pub fn fractal(&self, x: f32, y: f32, z: f32) -> f32 {
        (0..4)
            .map(|octave| {
                let f = (1 << octave) as f32;
                self.noise(x * f, y * f, z * f) / f
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn spread() {
        let perlin = super::Perlin::new(7);
        let values: Vec<f32> = (0..200_000)
            .map(|i| {
                let i = i as f32;
                perlin.fractal(i * 0.0137, i * 0.0071, i * 0.0029)
            })
            .collect();
        let rms = (values.iter().map(|v| v * v).sum::<f32>() / values.len() as f32).sqrt();
        println!("rms {rms}");
    }
}

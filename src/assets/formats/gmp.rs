//! Equipment gimmicks. Each sparse slot has five payload bytes in an eight-byte
//! stride. The block bitmap occupies slot zero, not a separate file header.
pub const PATH: &str = "chara/xls/equipmentparameter/gimmickparameter.gmp";
const BLOCK: usize = 160;
const STRIDE: usize = 8;

#[derive(Clone, Copy, Debug)]
pub struct Gmp<'a> {
    bytes: &'a [u8],
    blocks: u64,
}

impl<'a> Gmp<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, &'static str> {
        let blocks = u64::from_le_bytes(
            bytes
                .get(..8)
                .ok_or("missing GMP bitmap")?
                .try_into()
                .unwrap(),
        );
        if blocks & 1 == 0 || bytes.len() != blocks.count_ones() as usize * BLOCK * STRIDE {
            return Err("invalid GMP sparse block extent");
        }
        Ok(Self { bytes, blocks })
    }

    /// Missing blocks and reserved slot 0 are distinct from stored empty records.
    pub fn entry(self, set: usize) -> Option<Gimmick> {
        let block = set / BLOCK;
        if set == 0 || block >= 64 {
            return None;
        }
        let bit = 1u64 << block;
        if self.blocks & bit == 0 {
            return None;
        }
        let rank = (self.blocks & (bit - 1)).count_ones() as usize;
        let offset = (rank * BLOCK + set % BLOCK) * STRIDE;
        Some(Gimmick(u64::from_le_bytes(
            self.bytes[offset..offset + STRIDE].try_into().unwrap(),
        )))
    }

    /// Client lookup redirects set zero to set one (42ad60).
    pub fn lookup(self, set: u16) -> Option<Gimmick> {
        self.entry(usize::from(set.max(1)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gimmick(pub u64);
impl Gimmick {
    pub fn enabled(self) -> bool {
        self.0 & 1 != 0
    }
    pub fn smooth(self) -> bool {
        self.0 & 2 != 0
    }
    pub fn degrees(self) -> [u16; 3] {
        [2, 12, 22].map(|shift| ((self.0 >> shift) & 1023u64) as u16)
    }
    pub fn radians(self) -> [f32; 3] {
        self.degrees().map(|v| f32::from(v).to_radians())
    }
    pub fn scalar_byte(self) -> u8 {
        (self.0 >> 32) as u8
    }
    pub fn scalar(self, open: bool) -> f32 {
        let pair = self.scalar_byte();
        f32::from(if open { pair >> 4 } else { pair & 15 }) / 10.
    }
    pub fn angular_speed(self) -> f32 {
        if !self.smooth() {
            return -1.;
        }
        (self.radians().into_iter().fold(0., f32::max) * 7.2).min(25.)
    }
    pub fn scalar_speed(self) -> f32 {
        if !self.smooth() {
            return -1.;
        }
        (self.scalar(true) - self.scalar(false)).abs() / 0.14
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sparse_gmp_boundaries() {
        let mut b = vec![0; BLOCK * STRIDE * 2];
        b[..8].copy_from_slice(&(1u64 | (1 << 63)).to_le_bytes());
        b[8] = 3;
        b[BLOCK * 8] = 1;
        let table = Gmp::parse(&b).unwrap();
        assert_eq!(table.entry(0), None);
        assert_eq!(table.lookup(0), Some(Gimmick(3)));
        assert_eq!(table.entry(159), Some(Gimmick(0)));
        assert_eq!(table.entry(160), None);
        assert_eq!(table.entry(63 * 160), Some(Gimmick(1)));
        assert_eq!(table.entry(10239), Some(Gimmick(0)));
        assert_eq!(table.entry(10240), None);
        assert_eq!(table.entry(usize::MAX), None);
        assert!(Gmp::parse(&b[..b.len() - 1]).is_err());
        assert!(Gmp::parse(&b[..7]).is_err());
        let max = Gimmick(0xabcdef_f0_ffffffff);
        assert_eq!(max.degrees(), [1023; 3]);
        assert_eq!(max.angular_speed(), 25.);
        assert_eq!(max.scalar(true), 1.5);
    }
}

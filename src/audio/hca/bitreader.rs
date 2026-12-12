//! Bit-level reader for HCA decoding
//!
//! Uses a byte-aligned u32 accumulator with O(1) `peek`/`read`, mirroring the
//! width-specialized bitreaders used by reference C/C++ HCA decoders. A single
//! `peek(n)` reads up to 4 source bytes into a u32, masks off the already
//! consumed low bits, and right-shifts to align — instead of looping per bit.
//!
//! `bits == 0` returns 0 and reads past EOF return 0, matching the prior
//! per-bit `check_bit` semantics.

/// Bit reader for HCA data
pub struct BitReader<'a> {
    data: &'a [u8],
    position: usize, // Current bit position
}

impl<'a> BitReader<'a> {
    /// Create a new BitReader
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, position: 0 }
    }

    /// Create BitReader starting at byte offset
    pub fn with_offset(data: &'a [u8], byte_offset: usize) -> Self {
        Self {
            data,
            position: byte_offset * 8,
        }
    }

    /// Get current bit position
    #[inline]
    pub fn position(&self) -> usize {
        self.position
    }

    /// Borrow the underlying data slice. Used by hot loops that run their own
    /// register-resident bit accumulator and then sync `position` back.
    #[inline]
    pub(crate) fn data(&self) -> &'a [u8] {
        self.data
    }

    /// Set bit position
    #[inline]
    pub fn set_position(&mut self, pos: usize) {
        self.position = pos;
    }

    /// Peek at up to 32 bits without advancing position.
    ///
    /// Loads up to 4 bytes (big-endian, zero-padded past EOF) starting at the
    /// current bit's byte, drops the already-consumed low bits, and keeps the
    /// top `bits`. Branch-free on the fast path (>=4 bytes remaining) so it
    /// stays cheap under the hundreds of reads per subframe.
    #[inline]
    pub fn peek(&self, bits: usize) -> u32 {
        if bits == 0 || bits > 32 {
            return 0;
        }

        // Out-of-range reads return a full zero (matches vgmstream clhca.c bitreader),
        // rather than keeping the available high bits and zero-padding the low ones.
        if self.position + bits > self.data.len() * 8 {
            return 0;
        }

        let byte_idx = self.position >> 3;
        let bit_offset = (self.position & 7) as u32; // consumed bits in the leading byte

        // Fast path: at least 4 bytes available from byte_idx. This is by far
        // the common case since HCA blocks are hundreds of bytes and reads
        // happen near the front.
        let chunk = if byte_idx + 4 <= self.data.len() {
            u32::from_be_bytes(self.data[byte_idx..byte_idx + 4].try_into().unwrap())
        } else {
            // Slow path near EOF: load available bytes, zero-pad the rest.
            self.load_padded(byte_idx)
        };

        // Drop the already-consumed low bits, keep the top `bits`.
        (chunk << bit_offset) >> (32 - bits)
    }

    /// Load up to 4 bytes big-endian starting at `byte_idx`, zero-padded past
    /// EOF. Only used on the slow path when fewer than 4 bytes remain.
    #[inline(never)]
    fn load_padded(&self, byte_idx: usize) -> u32 {
        let mut chunk: u32 = 0;
        for k in 0..4 {
            chunk <<= 8;
            let pos = byte_idx + k;
            if pos < self.data.len() {
                chunk |= self.data[pos] as u32;
            }
        }
        chunk
    }

    /// Read bits and advance position
    #[inline]
    pub fn read(&mut self, bits: usize) -> u32 {
        let value = self.peek(bits);
        self.position += bits;
        value
    }

    /// Skip bits
    #[inline]
    pub fn skip(&mut self, bits: usize) {
        self.position += bits;
    }

    /// Start a register-resident forward-only accumulator at the current
    /// position. Call `BitAcc::sync` to write the consumed count back.
    #[inline]
    pub(crate) fn acc(&self) -> BitAcc<'a> {
        BitAcc::new(self.data, self.position)
    }
}
/// Register-resident, forward-only bit accumulator over a byte slice.
///
/// MSB-first: valid bits live in the high end of `acc`, unfilled low bits are
/// zero, which reproduces `BitReader`'s zero-padding-past-EOF semantics.
/// Keeping the next bits in a u64 avoids the per-read memory reload and bounds
/// machinery that `BitReader::read` incurs, so tight unpack loops stay in
/// registers. Reads must be <= 32 bits.
pub(crate) struct BitAcc<'a> {
    data: &'a [u8],
    byte_pos: usize,
    acc: u64,
    nbits: u32,
    /// Bits consumed relative to `base` (the starting bit position).
    consumed: usize,
    base: usize,
}

impl<'a> BitAcc<'a> {
    #[inline]
    fn new(data: &'a [u8], start: usize) -> Self {
        let mut s = Self {
            data,
            byte_pos: start >> 3,
            acc: 0,
            nbits: 0,
            consumed: 0,
            base: start,
        };
        s.refill();
        // Drop the already-consumed bits in the leading byte.
        let lead = (start & 7) as u32;
        s.acc <<= lead;
        s.nbits = s.nbits.saturating_sub(lead);
        s
    }

    #[inline]
    fn refill(&mut self) {
        while self.nbits <= 56 && self.byte_pos < self.data.len() {
            self.acc |= (self.data[self.byte_pos] as u64) << (56 - self.nbits);
            self.nbits += 8;
            self.byte_pos += 1;
        }
    }

    /// Read `bits` (1..=32) and advance. Reads past EOF yield zero bits.
    #[inline(always)]
    pub fn read(&mut self, bits: u32) -> u32 {
        debug_assert!((1..=32).contains(&bits));
        if self.nbits < 32 {
            self.refill();
        }
        let value = (self.acc >> (64 - bits)) as u32;
        self.acc <<= bits;
        self.nbits = self.nbits.saturating_sub(bits);
        self.consumed += bits as usize;
        value
    }

    /// Write the consumed bit count back to the reader this was forked from.
    #[inline]
    pub fn sync(&self, br: &mut BitReader<'_>) {
        br.set_position(self.base + self.consumed);
    }
}

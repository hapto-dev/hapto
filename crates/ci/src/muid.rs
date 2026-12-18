//! A device's MIDI-CI id.

/// A MIDI-CI unique id (MUID), which names one device's MIDI-CI on a port.
///
/// It's 28 bits, sent as four 7-bit bytes, lowest first. A device takes a
/// random one each time it starts and a new one when an Invalidate MUID names
/// it (MIDI-CI section 3.3). `0x0FFFFF00` to `0x0FFFFFFE` are reserved, and
/// `0x0FFFFFFF` is [`Muid::BROADCAST`].
///
/// # Examples
///
/// ```
/// use hapto_ci::Muid;
///
/// let muid = Muid::new(0x0A1B2C3).ok_or("past 28 bits")?;
/// assert_eq!(muid.to_bytes(), [0x43, 0x65, 0x06, 0x05]);
/// assert_eq!(Muid::from_bytes([0x43, 0x65, 0x06, 0x05]), Some(muid));
/// assert_eq!(Muid::BROADCAST.to_bytes(), [0x7F; 4]);
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Muid(u32);

impl Muid {
    /// The broadcast MUID, which every device reads, `7F 7F 7F 7F` on the
    /// wire.
    pub const BROADCAST: Muid = Muid(0x0FFF_FFFF);

    /// The lowest reserved MUID.
    const RESERVED: u32 = 0x0FFF_FF00;

    /// The widest MUID, 28 bits.
    const MAX: u32 = 0x0FFF_FFFF;

    /// Returns the MUID `value`, or `None` if it's wider than 28 bits.
    #[must_use]
    pub const fn new(value: u32) -> Option<Muid> {
        if value <= Self::MAX {
            Some(Muid(value))
        } else {
            None
        }
    }

    /// Returns a MUID made from the low 28 bits of `bits`, moved out of the
    /// reserved range and off the broadcast MUID.
    ///
    /// The caller takes `bits` from a source of randomness, such as the
    /// `getrandom` crate, because MIDI-CI asks each device for a random MUID,
    /// so that two devices that start together take different ones.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::Muid;
    ///
    /// let muid = Muid::from_random(0xFFFF_FFFF);
    /// assert!(!muid.is_reserved() && !muid.is_broadcast());
    /// ```
    #[must_use]
    pub const fn from_random(bits: u32) -> Muid {
        let value = bits & Self::MAX;
        // The 256 values from the reserved floor up fold down below it, which
        // makes those 256 MUIDs twice as likely. The bias is too small to
        // change the chance of a collision.
        if value >= Self::RESERVED {
            Muid(value.wrapping_sub(0x100))
        } else {
            Muid(value)
        }
    }

    /// Returns the MUID's 28 bits.
    #[must_use]
    pub const fn value(self) -> u32 {
        self.0
    }

    /// Returns whether this is the broadcast MUID.
    #[must_use]
    pub const fn is_broadcast(self) -> bool {
        self.0 == Self::MAX
    }

    /// Returns whether MIDI-CI reserves this MUID, `0x0FFFFF00` to
    /// `0x0FFFFFFE`, so that no device may take it.
    #[must_use]
    pub const fn is_reserved(self) -> bool {
        self.0 >= Self::RESERVED && self.0 < Self::MAX
    }

    /// Returns the MUID as it goes on the wire, 7 bits a byte, lowest first.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; 4] {
        let v = self.0;
        [
            (v & 0x7F) as u8,
            ((v >> 7) & 0x7F) as u8,
            ((v >> 14) & 0x7F) as u8,
            ((v >> 21) & 0x7F) as u8,
        ]
    }

    /// Returns the MUID that four wire bytes carry, or `None` if one of them
    /// has its top bit set.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 4]) -> Option<Muid> {
        let [a, b, c, d] = bytes;
        if (a | b | c | d) & 0x80 != 0 {
            return None;
        }
        Some(Muid(
            a as u32 | (b as u32) << 7 | (c as u32) << 14 | (d as u32) << 21,
        ))
    }
}

/// The MUIDs that a device takes after its first, after a collision or an
/// Invalidate MUID, from a generator seeded with the first one's random bits.
#[cfg(feature = "alloc")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Renewal(u32);

#[cfg(feature = "alloc")]
impl Renewal {
    /// Returns a generator seeded with `random`.
    pub(crate) const fn new(random: u32) -> Renewal {
        // Different bits give different seeds, so two devices don't share a
        // sequence. xorshift32 stays at 0 forever, so a seed of 0 is
        // replaced.
        let seed = random.rotate_left(13) ^ 0x9E37_79B9;
        Renewal(if seed == 0 { 0x9E37_79B9 } else { seed })
    }

    /// Returns the next MUID that isn't `taken`. The caller's set of taken
    /// MUIDs is small, so this ends after a try or two.
    pub(crate) fn next(&mut self, taken: impl Fn(Muid) -> bool) -> Muid {
        loop {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            self.0 = x;
            let muid = Muid::from_random(x);
            if !taken(muid) {
                return muid;
            }
        }
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::Renewal;

    #[test]
    fn a_seed_of_zero_still_gives_new_muids() {
        // These bits make the seed 0, at which xorshift32 would stay.
        let mut renewal = Renewal::new(0x9E37_79B9_u32.rotate_right(13));
        let muids: [_; 4] = core::array::from_fn(|_| renewal.next(|_| false));
        for (index, muid) in muids.iter().enumerate() {
            assert!(!muids[..index].contains(muid), "{muids:?}");
        }
    }
}

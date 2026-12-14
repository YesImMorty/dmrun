use std::cell::Cell;

thread_local! {
    static RNG: Cell<u64> = Cell::new(
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1,
    );
}

fn next_u64() -> u64 {
    RNG.with(|r| {
        let mut x = r.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        r.set(x);
        x
    })
}

pub fn seed(n: u64) {
    RNG.with(|r| r.set(n.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1));
}

/// The xorshift cursor advances on each draw. Re-seeding would repeat the
/// beginning of the round after every restore.
pub(crate) fn rng_cursor() -> u64 {
    RNG.with(Cell::get)
}

pub(crate) fn restore_rng_cursor(cursor: std::num::NonZeroU64) {
    RNG.with(|r| r.set(cursor.get()));
}

pub fn rand_below(n: u32) -> u32 {
    if n == 0 {
        0
    } else {
        (next_u64() % n as u64) as u32
    }
}

pub fn rand_unit() -> f32 {
    (next_u64() >> 40) as f32 / (1u64 << 24) as f32
}

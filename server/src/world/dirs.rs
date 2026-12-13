pub fn dir_between(p: (i32, i32, i32), q: (i32, i32, i32)) -> i32 {
    let mut d = 0;
    if q.1 > p.1 {
        d |= 1;
    } else if q.1 < p.1 {
        d |= 2;
    }
    if q.0 > p.0 {
        d |= 4;
    } else if q.0 < p.0 {
        d |= 8;
    }
    d
}

pub fn dir_offset(dir: i32) -> (i32, i32) {
    let mut dx = 0;
    let mut dy = 0;
    if dir & 1 != 0 {
        dy += 1;
    }
    if dir & 2 != 0 {
        dy -= 1;
    }
    if dir & 4 != 0 {
        dx += 1;
    }
    if dir & 8 != 0 {
        dx -= 1;
    }
    (dx, dy)
}

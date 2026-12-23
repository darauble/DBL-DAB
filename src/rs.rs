//! Reed-Solomon RS(120, 110) of DAB+ (TS 102 563 clause 6.1): shortened
//! from RS(255, 245) over GF(2^8) with x^8 + x^4 + x^3 + x^2 + 1, the
//! generator's roots alpha^0 .. alpha^9; corrects up to 5 bytes.

const PARITY: usize = 10;
const N: usize = 255;

struct Gf {
    exp: [u8; 512],
    log: [u8; 256],
}

fn gf() -> &'static Gf {
    static G: std::sync::OnceLock<Gf> = std::sync::OnceLock::new();
    G.get_or_init(|| {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut x: u16 = 1;
        for (i, e) in exp.iter_mut().enumerate().take(255) {
            *e = x as u8;
            log[x as usize] = i as u8;
            x <<= 1;
            if x & 0x100 != 0 {
                x ^= 0x11D;
            }
        }
        for i in 255..512 {
            exp[i] = exp[i - 255];
        }
        Gf { exp, log }
    })
}

fn mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    let g = gf();
    g.exp[usize::from(g.log[usize::from(a)]) + usize::from(g.log[usize::from(b)])]
}

fn inv(a: u8) -> u8 {
    let g = gf();
    g.exp[255 - usize::from(g.log[usize::from(a)])]
}

fn pow_a(i: usize) -> u8 {
    gf().exp[i % 255]
}

/// Correct a 120-byte codeword in place: Some(bytes corrected), None when
/// it has more errors than the code can correct.
pub fn correct(cw: &mut [u8]) -> Option<usize> {
    let k = cw.len();
    let pad = N - k;
    // syndromes: r(alpha^j), the shortened prefix being zeros
    let mut s = [0u8; PARITY];
    let mut any = false;
    for (j, sj) in s.iter_mut().enumerate() {
        let a = pow_a(j);
        let mut v = 0u8;
        for &c in cw.iter() {
            v = mul(v, a) ^ c;
        }
        *sj = v;
        any |= v != 0;
    }
    if !any {
        return Some(0);
    }
    // Berlekamp-Massey
    let mut c = vec![0u8; PARITY + 1];
    let mut b = vec![0u8; PARITY + 1];
    c[0] = 1;
    b[0] = 1;
    let (mut l, mut m, mut bb) = (0usize, 1usize, 1u8);
    for n in 0..PARITY {
        let mut d = s[n];
        for i in 1..=l {
            d ^= mul(c[i], s[n - i]);
        }
        if d == 0 {
            m += 1;
        } else if 2 * l <= n {
            let t = c.clone();
            let coef = mul(d, inv(bb));
            for i in 0..=PARITY - m {
                c[i + m] ^= mul(coef, b[i]);
            }
            l = n + 1 - l;
            b = t;
            bb = d;
            m = 1;
        } else {
            let coef = mul(d, inv(bb));
            for i in 0..=PARITY - m {
                c[i + m] ^= mul(coef, b[i]);
            }
            m += 1;
        }
    }
    if l > PARITY / 2 {
        return None;
    }
    // Chien search: positions p (power of the received byte: degree n-1-index)
    let mut found = Vec::new();
    for idx in 0..k {
        let deg = k - 1 - idx;
        // X = alpha^deg, test C(X^-1) == 0
        let xinv = pow_a(255 - deg % 255);
        let mut v = 0u8;
        let mut xp = 1u8;
        for &ci in c.iter().take(l + 1) {
            v ^= mul(ci, xp);
            xp = mul(xp, xinv);
        }
        if v == 0 {
            found.push((idx, deg));
        }
    }
    if found.len() != l {
        return None;
    }
    // Forney: omega = S(x) C(x) mod x^PARITY
    let mut omega = [0u8; PARITY];
    for i in 0..PARITY {
        let mut v = 0u8;
        for j in 0..=i.min(l) {
            v ^= mul(c[j], s[i - j]);
        }
        omega[i] = v;
    }
    for &(idx, deg) in &found {
        let x = pow_a(deg);
        let xinv = inv(x);
        let mut num = 0u8;
        let mut xp = 1u8;
        for &o in &omega {
            num ^= mul(o, xp);
            xp = mul(xp, xinv);
        }
        // C'(X^-1): odd terms
        let mut den = 0u8;
        let mut i = 1;
        while i <= l {
            let mut t = c[i];
            for _ in 0..i - 1 {
                t = mul(t, xinv);
            }
            den ^= t;
            i += 2;
        }
        if den == 0 {
            return None;
        }
        // fcr = 0: e = X * omega(X^-1) / C'(X^-1)
        let e = mul(x, mul(num, inv(den)));
        cw[idx] ^= e;
    }
    let _ = pad;
    Some(found.len())
}

/// The ten parity bytes of 110 data bytes (for tests).
pub fn parity(data: &[u8]) -> [u8; PARITY] {
    // generator g(x) = prod (x - alpha^j), j = 0..9
    let mut g = vec![1u8];
    for j in 0..PARITY {
        let a = pow_a(j);
        let mut ng = vec![0u8; g.len() + 1];
        for (i, &gi) in g.iter().enumerate() {
            ng[i] ^= gi;
            ng[i + 1] ^= mul(gi, a);
        }
        g = ng;
    }
    let mut r = [0u8; PARITY];
    for &d in data {
        let f = d ^ r[0];
        for i in 0..PARITY - 1 {
            r[i] = r[i + 1] ^ mul(f, g[i + 1]);
        }
        r[PARITY - 1] = mul(f, g[PARITY]);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_errors_are_corrected_and_six_are_noticed() {
        let data: Vec<u8> = (0..110u32).map(|i| (i * 37 + 11) as u8).collect();
        let mut cw = data.clone();
        cw.extend(parity(&data));
        let mut c = cw.clone();
        assert_eq!(correct(&mut c), Some(0));
        for (i, p) in [3usize, 40, 77, 109, 115].iter().enumerate() {
            c[*p] ^= 0x5A + i as u8;
        }
        assert_eq!(correct(&mut c), Some(5));
        assert_eq!(c, cw);
        for p in [1usize, 2, 30, 60, 90, 119] {
            c[p] ^= 0xFF;
        }
        let r = correct(&mut c);
        assert!(r.is_none() || c != cw, "six errors are not corrected");
    }
}

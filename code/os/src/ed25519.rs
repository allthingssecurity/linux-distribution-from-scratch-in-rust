//! Ed25519 signatures (RFC 8032). The package manager needs `verify`; the
//! publisher's pkgtool needs `public_key` and `sign`.
//!
//! Three kinds of numbers appear. Field numbers are taken modulo the prime
//! p = 2^255 - 19. Points are pairs (x, y) of field numbers on the curve
//! -x^2 + y^2 = 1 + d x^2 y^2. Scalars count how many times a point is
//! added to itself, modulo L, the number of points in the group we use.
//! This code takes the same time for every input only by accident: fine
//! for checking signatures, not for signing on a machine others share.
use crate::sha512::sha512;

/// The low 51 bits.
const LOW51: u64 = (1 << 51) - 1;

/// A number modulo p, in five pieces of 51 bits ("limbs"), lowest first:
/// the product of two pieces fits in a u128.
#[derive(Clone, Copy)]
struct Field([u64; 5]);

impl Field {
    const ZERO: Field = Field([0; 5]);
    const ONE: Field = Field([1, 0, 0, 0, 0]);

    /// A small number.
    fn small(n: u64) -> Field {
        Field([n & LOW51, n >> 51, 0, 0, 0])
    }

    /// 32 bytes, lowest first, to a field number (the top bit is not used).
    fn from_bytes(bytes: &[u8; 32]) -> Field {
        let mut limbs = [0u64; 5];
        for (i, limb) in limbs.iter_mut().enumerate() {
            let first_bit = 51 * i;
            let mut word = 0u64;
            for j in 0..8 {
                if let Some(&byte) = bytes.get(first_bit / 8 + j) {
                    word |= (byte as u64) << (8 * j);
                }
            }
            *limb = (word >> (first_bit % 8)) & LOW51;
        }
        Field(limbs)
    }

    /// Move what is above 51 bits in each limb into the next one. What
    /// goes past the top limb comes back at the bottom times 19, because
    /// 2^255 = 19 modulo p.
    fn carry(mut self) -> Field {
        for _ in 0..2 {
            for i in 0..4 {
                self.0[i + 1] += self.0[i] >> 51;
                self.0[i] &= LOW51;
            }
            self.0[0] += 19 * (self.0[4] >> 51);
            self.0[4] &= LOW51;
        }
        self
    }

    /// The number as 32 bytes, lowest first, fully reduced below p.
    fn to_bytes(self) -> [u8; 32] {
        let mut t = self.carry().0;
        // If t >= p, then t + 19 reaches 2^255: q is 1 then, else 0.
        let mut q = (t[0] + 19) >> 51;
        for limb in &t[1..] {
            q = (limb + q) >> 51;
        }
        t[0] += 19 * q;
        for i in 0..4 {
            t[i + 1] += t[i] >> 51;
            t[i] &= LOW51;
        }
        t[4] &= LOW51; // dropping bit 255 takes away the 2^255 of t + 19 - p
        let mut bytes = [0u8; 32];
        let (mut bits, mut count, mut k) = (0u128, 0, 0);
        for limb in t {
            bits |= (limb as u128) << count;
            count += 51;
            while count >= 8 && k < 32 {
                bytes[k] = bits as u8;
                bits >>= 8;
                count -= 8;
                k += 1;
            }
        }
        if k < 32 {
            bytes[k] = bits as u8;
        }
        bytes
    }

    fn add(self, other: Field) -> Field {
        let mut sum = self;
        for i in 0..5 {
            sum.0[i] += other.0[i];
        }
        sum.carry()
    }

    fn sub(self, other: Field) -> Field {
        // Add 2p first, so that no limb goes below zero.
        const TWO_P: [u64; 5] =
            [0xFFFFFFFFFFFDA, 0xFFFFFFFFFFFFE, 0xFFFFFFFFFFFFE, 0xFFFFFFFFFFFFE, 0xFFFFFFFFFFFFE];
        let mut difference = self;
        for (i, two_p) in TWO_P.iter().enumerate() {
            difference.0[i] = difference.0[i] + two_p - other.0[i];
        }
        difference.carry()
    }

    fn negate(self) -> Field {
        Field::ZERO.sub(self)
    }

    fn mul(self, other: Field) -> Field {
        let (a, b) = (self.0, other.0);
        let mut t = [0u128; 5];
        for i in 0..5 {
            for j in 0..5 {
                let product = a[i] as u128 * b[j] as u128;
                // Limb i + j; from limb 5 on, it wraps to the bottom times 19.
                if i + j < 5 {
                    t[i + j] += product;
                } else {
                    t[i + j - 5] += product * 19;
                }
            }
        }
        let mut limbs = [0u64; 5];
        let mut carry = 0u128;
        for i in 0..5 {
            let value = t[i] + carry;
            limbs[i] = value as u64 & LOW51;
            carry = value >> 51;
        }
        limbs[0] += carry as u64 * 19;
        Field(limbs).carry()
    }

    fn square(self) -> Field {
        self.mul(self)
    }

    /// self to the power `exponent` (32 bytes, lowest first): square for
    /// each bit, from the top, and multiply where the bit is 1.
    fn power(self, exponent: &[u8; 32]) -> Field {
        let mut result = Field::ONE;
        for bit in (0..256).rev() {
            result = result.square();
            if exponent[bit / 8] >> (bit % 8) & 1 == 1 {
                result = result.mul(self);
            }
        }
        result
    }

    /// 1/self: self to the power p - 2 (Fermat's little theorem).
    fn invert(self) -> Field {
        let mut p_minus_2 = [0xffu8; 32];
        (p_minus_2[0], p_minus_2[31]) = (0xeb, 0x7f);
        self.power(&p_minus_2)
    }

    fn equals(self, other: Field) -> bool {
        self.to_bytes() == other.to_bytes()
    }

    fn is_odd(self) -> bool {
        self.to_bytes()[0] & 1 == 1
    }
}

/// The curve's constant d = -121665/121666.
fn curve_d() -> Field {
    Field::small(121665).negate().mul(Field::small(121666).invert())
}

/// A square root of -1: 2 to the power (p - 1)/4.
fn root_of_minus_one() -> Field {
    let mut exponent = [0xffu8; 32];
    (exponent[0], exponent[31]) = (0xfb, 0x1f);
    Field::small(2).power(&exponent)
}

/// A point in "extended" coordinates: x = X/Z, y = Y/Z, and T = XY/Z.
/// They let points be added with no division.
#[derive(Clone, Copy)]
struct Point {
    x: Field,
    y: Field,
    z: Field,
    t: Field,
}

impl Point {
    /// The point that changes nothing when added: (0, 1).
    const NEUTRAL: Point = Point { x: Field::ZERO, y: Field::ONE, z: Field::ONE, t: Field::ZERO };

    /// Add two points (the formula works for a point and itself too).
    /// `d2` is 2d, which every addition needs.
    fn add(self, q: Point, d2: Field) -> Point {
        let a = self.y.sub(self.x).mul(q.y.sub(q.x));
        let b = self.y.add(self.x).mul(q.y.add(q.x));
        let c = self.t.mul(d2).mul(q.t);
        let d = self.z.add(self.z).mul(q.z);
        let (e, f, g, h) = (b.sub(a), d.sub(c), d.add(c), b.add(a));
        Point { x: e.mul(f), y: g.mul(h), t: e.mul(h), z: f.mul(g) }
    }

    /// The point added to itself `n` times (n is 32 bytes, lowest first):
    /// double for each bit, from the top, and add where the bit is 1.
    fn times(self, n: &[u8; 32], d2: Field) -> Point {
        let mut result = Point::NEUTRAL;
        for bit in (0..256).rev() {
            result = result.add(result, d2);
            if n[bit / 8] >> (bit % 8) & 1 == 1 {
                result = result.add(self, d2);
            }
        }
        result
    }

    /// The point as 32 bytes: y, with x's lowest bit in the top bit.
    fn encode(self) -> [u8; 32] {
        let z_inverse = self.z.invert();
        let (x, y) = (self.x.mul(z_inverse), self.y.mul(z_inverse));
        let mut bytes = y.to_bytes();
        bytes[31] |= (x.is_odd() as u8) << 7;
        bytes
    }

    /// 32 bytes back to a point: y is given; x comes from the curve's
    /// equation, x^2 = (y^2 - 1) / (d y^2 + 1), as a square root. None if
    /// the bytes are not a point.
    fn decode(bytes: &[u8; 32]) -> Option<Point> {
        let y = Field::from_bytes(bytes);
        let mut without_sign = *bytes;
        without_sign[31] &= 0x7f;
        if y.to_bytes() != without_sign {
            return None; // y was not below p
        }
        let u = y.square().sub(Field::ONE);
        let v = curve_d().mul(y.square()).add(Field::ONE);
        // A root of u/v: u v^3 (u v^7)^((p-5)/8), from RFC 8032 section 5.1.3.
        let mut exponent = [0xffu8; 32];
        (exponent[0], exponent[31]) = (0xfd, 0x0f);
        let v3 = v.square().mul(v);
        let mut x = u.mul(v3).mul(u.mul(v3.square().mul(v)).power(&exponent));
        let check = v.mul(x.square());
        if check.equals(u.negate()) {
            x = x.mul(root_of_minus_one());
        } else if !check.equals(u) {
            return None; // u/v has no square root
        }
        let want_odd = bytes[31] >> 7 == 1;
        if x.equals(Field::ZERO) && want_odd {
            return None;
        }
        if x.is_odd() != want_odd {
            x = x.negate();
        }
        Some(Point { x, y, z: Field::ONE, t: x.mul(y) })
    }
}

/// The base point B, the one every key starts from: y = 4/5, x even.
fn base_point() -> Point {
    let y = Field::small(4).mul(Field::small(5).invert());
    Point::decode(&y.to_bytes()).unwrap()
}

/// L = 2^252 + 27742317777372353535851937790883648493, lowest byte first.
const L: [u8; 32] = [
    0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
];

/// a >= b, for numbers stored lowest byte first.
fn at_least(a: &[u8; 32], b: &[u8; 32]) -> bool {
    for i in (0..32).rev() {
        if a[i] != b[i] {
            return a[i] > b[i];
        }
    }
    true
}

/// a = a - L.
fn subtract_l(a: &mut [u8; 32]) {
    let mut borrow = 0i16;
    for i in 0..32 {
        let value = a[i] as i16 - L[i] as i16 - borrow;
        borrow = (value < 0) as i16;
        a[i] = value.rem_euclid(256) as u8;
    }
}

/// Any number (such as SHA-512's 64 bytes, lowest first) modulo L: take in
/// its bits from the top, doubling, and subtract L whenever we reach it.
fn modulo_l(number: &[u8]) -> [u8; 32] {
    let mut r = [0u8; 32];
    for bit in (0..number.len() * 8).rev() {
        let mut carry = number[bit / 8] >> (bit % 8) & 1;
        for byte in r.iter_mut() {
            let doubled = (*byte as u16) << 1 | carry as u16;
            *byte = doubled as u8;
            carry = (doubled >> 8) as u8;
        }
        if at_least(&r, &L) {
            subtract_l(&mut r);
        }
    }
    r
}

/// (a * b + c) modulo L: multiply as at school, a byte at a time.
fn multiply_add(a: &[u8; 32], b: &[u8; 32], c: &[u8; 32]) -> [u8; 32] {
    let mut columns = [0u32; 64];
    for i in 0..32 {
        for j in 0..32 {
            columns[i + j] += a[i] as u32 * b[j] as u32;
        }
        columns[i] += c[i] as u32;
    }
    let mut bytes = [0u8; 64];
    let mut carry = 0u32;
    for i in 0..64 {
        let value = columns[i] + carry;
        bytes[i] = value as u8;
        carry = value >> 8;
    }
    modulo_l(&bytes)
}

/// From the 32-byte secret seed: the secret scalar a (its bits "clamped"
/// as RFC 8032 says) and a prefix for making each signature's nonce.
fn expand(seed: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
    let hash = sha512(seed);
    let mut a: [u8; 32] = hash[..32].try_into().unwrap();
    a[0] &= 248;
    a[31] &= 127;
    a[31] |= 64;
    (a, hash[32..].try_into().unwrap())
}

/// The public key for a secret seed: the base point taken a times.
pub fn public_key(seed: &[u8; 32]) -> [u8; 32] {
    let d2 = curve_d().add(curve_d());
    base_point().times(&expand(seed).0, d2).encode()
}

/// Sign a message: R = rB for a nonce r made from the seed and the
/// message; S = r + h a, with h the hash of R, the public key and the
/// message. The signature is R then S.
pub fn sign(seed: &[u8; 32], message: &[u8]) -> [u8; 64] {
    let d2 = curve_d().add(curve_d());
    let (a, prefix) = expand(seed);
    let public = base_point().times(&a, d2).encode();
    let r = modulo_l(&sha512(&[&prefix[..], message].concat()));
    let big_r = base_point().times(&r, d2).encode();
    let h = modulo_l(&sha512(&[&big_r[..], &public, message].concat()));
    let s = multiply_add(&h, &a, &r);
    let mut signature = [0u8; 64];
    signature[..32].copy_from_slice(&big_r);
    signature[32..].copy_from_slice(&s);
    signature
}

/// Check a signature: S B must equal R + h A, where A is the public key.
/// (Both sides are r B + h a B when the signer knew a.)
pub fn verify(public: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    let d2 = curve_d().add(curve_d());
    let big_r: [u8; 32] = signature[..32].try_into().unwrap();
    let s: [u8; 32] = signature[32..].try_into().unwrap();
    let (Some(a), Some(r_point)) = (Point::decode(public), Point::decode(&big_r)) else { return false };
    if at_least(&s, &L) {
        return false; // S must be below L, or one signature would have many forms
    }
    let h = modulo_l(&sha512(&[&big_r[..], public, message].concat()));
    let left = base_point().times(&s, d2);
    let right = r_point.add(a.times(&h, d2), d2);
    left.encode() == right.encode()
}

// SPDX-License-Identifier: Apache-2.0
//! WebSocket 握手所需的 SHA1 与 Base64 最小实现（RFC 6455 accept 计算零外部依赖）。

const RR3_WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

pub fn rr3_sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for block in msg.chunks_exact(64) {
        rr3_sha1_block(&mut h, block);
    }
    let mut out = [0u8; 20];
    for (i, w) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&w.to_be_bytes());
    }
    out
}

fn rr3_sha1_block(h: &mut [u32; 5], block: &[u8]) {
    let mut w = [0u32; 80];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([
            block[i * 4],
            block[i * 4 + 1],
            block[i * 4 + 2],
            block[i * 4 + 3],
        ]);
    }
    for i in 16..80 {
        w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
    }
    let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
    for (i, wi) in w.iter().enumerate() {
        let (f, k) = rr3_sha1_f(i, b, c, d);
        let t = a
            .rotate_left(5)
            .wrapping_add(f)
            .wrapping_add(e)
            .wrapping_add(k)
            .wrapping_add(*wi);
        e = d;
        d = c;
        c = b.rotate_left(30);
        b = a;
        a = t;
    }
    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
}

const RR3_SHA_F: [fn(u32, u32, u32) -> u32; 4] = [
    |b, c, d| (b & c) | ((!b) & d),
    |b, c, d| b ^ c ^ d,
    |b, c, d| (b & c) | (b & d) | (c & d),
    |b, c, d| b ^ c ^ d,
];
const RR3_SHA_K: [u32; 4] = [0x5A827999, 0x6ED9EBA1, 0x8F1BBCDC, 0xCA62C1D6];

fn rr3_sha1_f(i: usize, b: u32, c: u32, d: u32) -> (u32, u32) {
    let q = (i / 20).min(3);
    (RR3_SHA_F[q](b, c, d), RR3_SHA_K[q])
}

pub fn rr3_b64(data: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let v = (b0 << 16) | (b1 << 8) | b2;
        out.push(TBL[((v >> 18) & 63) as usize] as char);
        out.push(TBL[((v >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TBL[((v >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TBL[(v & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn rr3_ws_accept(key: &str) -> String {
    let mut src = Vec::with_capacity(key.len() + RR3_WS_GUID.len());
    src.extend_from_slice(key.as_bytes());
    src.extend_from_slice(RR3_WS_GUID.as_bytes());
    rr3_b64(&rr3_sha1(&src))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors() {
        assert_eq!(rr3_b64(&rr3_sha1(b"abc")), "qZk+NkcGgWq6PiVxeFDCbJzQ2J0=");
        assert_eq!(rr3_b64(b""), "");
        assert_eq!(rr3_b64(b"f"), "Zg==");
        assert_eq!(rr3_b64(b"fo"), "Zm8=");
        assert_eq!(rr3_b64(b"foo"), "Zm9v");
        assert_eq!(
            rr3_ws_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }
}

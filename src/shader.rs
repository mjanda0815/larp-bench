//! The title's two shaders: hand-assembled GFX10 code in the container layout
//! that larp documents in `larp-shader/src/native.rs`.

const ABSENT: u64 = 0xDEAD_BEEF_DEAD_BEEF;

struct Bytes(Vec<u8>);
impl Bytes {
    fn u32(&mut self, at: usize, v: u32) {
        self.0[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, at: usize, v: u64) {
        self.0[at..at + 8].copy_from_slice(&v.to_le_bytes());
    }
}

#[derive(Clone, Copy)]
enum Stage {
    Vertex,
    Pixel,
}

/// A root parameter: type (0 constants, 3 table), user SGPRs, first one, slot.
struct Root(u32, u32, u8, u8);
/// A used descriptor: type (0 SRV, 1 sampler), dwords, user SGPR, slot.
struct Used(u8, u8, u8, u8);

fn s_mov(dst: u32, src: u32) -> u32 {
    0xBE80_0300 | dst << 16 | src
}
fn vop1(op: u32, dst: u32, src: u32) -> u32 {
    0x7E00_0000 | dst << 17 | op << 9 | src
}
fn vop2(op: u32, dst: u32, src0: u32, vsrc1: u32) -> u32 {
    op << 25 | dst << 17 | vsrc1 << 9 | src0
}
fn interp(op: u32, dst: u32, chan: u32, vsrc: u32) -> u32 {
    0x32 << 26 | dst << 18 | op << 16 | chan << 8 | vsrc
}
fn exp(target: u32, v: [u32; 4], done: bool, vm: bool) -> [u32; 2] {
    [
        0x3E << 26 | u32::from(vm) << 12 | u32::from(done) << 11 | target << 4 | 0xF,
        v[0] | v[1] << 8 | v[2] << 16 | v[3] << 24,
    ]
}
const V: u32 = 256;
const INT: u32 = 128;
const ONE: u32 = 242;
const END: u32 = 0xBF81_0000;

/// A triangle from root constants (x, y, size): no vertex buffer.
pub fn vertex() -> Vec<u8> {
    const ADD: u32 = 3;
    const MUL: u32 = 8;
    const SHIFT_RIGHT: u32 = 0x16;
    const AND: u32 = 0x1B;
    const MOV: u32 = 1;
    const TO_FLOAT: u32 = 6;
    let mut c = vec![
        vop2(AND, 1, INT + 1, 0),
        vop2(SHIFT_RIGHT, 4, INT + 1, 0),
        vop1(TO_FLOAT, 1, V + 1),
        vop1(TO_FLOAT, 4, V + 4),
        vop2(MUL, 5, 2, 1),
        vop2(MUL, 6, 2, 4),
        vop2(ADD, 5, 0, 5),
        vop2(ADD, 6, 1, 6),
        vop1(MOV, 7, INT),
        vop1(MOV, 8, ONE),
    ];
    c.extend(exp(12, [5, 6, 7, 8], true, false));
    c.extend(exp(32, [1, 4, 7, 8], false, false));
    c.push(END);
    container(
        Stage::Vertex,
        &c,
        &[Root(0, 4, 0, 0)],
        &[],
        &signature(&[("SV_VertexID", 6, 1, 0, 1)]),
        &signature(&[("SV_Position", 1, 3, 0, 15), ("TEXCOORD", 0, 3, 1, 15)]),
    )
}

/// One trilinear texture sample.
pub fn pixel() -> Vec<u8> {
    let mut c = vec![
        s_mov(4, 0),
        s_mov(5, INT),
        s_mov(6, 1),
        s_mov(7, INT),
        0xF40C_0202,
        0xFA00_0000, // s_load_dwordx8 s[8:15], s[4:5], 0
        0xF408_0403,
        0xFA00_0000, // s_load_dwordx4 s[16:19], s[6:7], 0
        interp(0, 2, 0, 0),
        interp(1, 2, 0, 1),
        interp(0, 3, 1, 0),
        interp(1, 3, 1, 1),
        // image_sample v[4:7], v[2:3], s[8:15], s[16:19] dmask:0xf dim:2d
        0x3C << 26 | 0x20 << 18 | 0xF << 8 | 1 << 3,
        4 << 21 | 2 << 16 | 4 << 8 | 2,
    ];
    c.extend(exp(0, [4, 5, 6, 7], true, true));
    c.push(END);
    container(
        Stage::Pixel,
        &c,
        &[Root(3, 1, 0, 1), Root(3, 1, 1, 2)],
        &[Used(0, 8, 0, 1), Used(1, 4, 1, 2)],
        &signature(&[("SV_Position", 1, 3, 0, 15), ("TEXCOORD", 0, 3, 1, 15)]),
        &signature(&[("SV_Target", 64, 3, 0, 15)]),
    )
}

/// `ISG1`/`OSG1`: (name, system value, component type, row, mask).
fn signature(rows: &[(&str, u32, u32, u32, u8)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend((rows.len() as u32).to_le_bytes());
    out.extend(8u32.to_le_bytes());
    let mut name = 8 + 32 * rows.len() as u32;
    for &(n, system, comp, row, mask) in rows {
        for v in [0, name, 0, system, comp, row, u32::from(mask) | u32::from(mask) << 8, 0] {
            out.extend(v.to_le_bytes());
        }
        name += n.len() as u32 + 1;
    }
    for r in rows {
        out.extend(r.0.as_bytes());
        out.push(0);
    }
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

fn container(stage: Stage, code: &[u32], roots: &[Root], used: &[Used], isg: &[u8], osg: &[u8]) -> Vec<u8> {
    const RECORD: usize = 0x68;
    const DATA: usize = RECORD + 0x54;
    let layout = DATA + 0xE00;
    let uses = layout + 20 * roots.len();
    let code_at = (uses + 20 * used.len()).next_multiple_of(256);
    let mut p = Bytes(vec![0; code_at]);
    p.u64(0, 6);
    for slot in [0x08, 0x10, 0x18, 0x20, 0x28, 0x30, 0x48, 0x60] {
        p.u64(slot, ABSENT);
    }
    p.u64(if matches!(stage, Stage::Vertex) { 0x28 } else { 0x30 }, RECORD as u64);
    p.u64(RECORD, code_at as u64);
    p.u64(RECORD + 8, code.len() as u64 * 4);
    p.u32(RECORD + 0x14, 1 << 5);
    p.u64(RECORD + 0x28, layout as u64);
    p.u64(RECORD + 0x30, uses as u64);
    p.u32(RECORD + 0x38, roots.len() as u32);
    p.u32(RECORD + 0x3C, used.len() as u32);
    p.u32(RECORD + 0x50, 16 | 32 << 20);
    for (i, r) in roots.iter().enumerate() {
        let at = layout + 20 * i;
        p.u32(at, r.0);
        p.u32(at + 8, r.1);
        p.0[at + 16] = r.2;
        p.0[at + 17] = r.3;
    }
    for (i, u) in used.iter().enumerate() {
        let at = uses + 20 * i;
        p.0[at] = u.0;
        p.0[at + 1] = 3;
        p.0[at + 16] = u.1;
        p.0[at + 17] = u.2;
        p.0[at + 18] = u.3;
    }
    match stage {
        Stage::Vertex => {
            // Output: generic, row 1, param 0.
            p.0[DATA + 0xC8..DATA + 0xCE].copy_from_slice(&[6, 1, 0, 1, 0, 0]);
            p.u32(DATA + 0x188, 1);
        }
        Stage::Pixel => {
            // Input: generic, row 1, channels xy, attribute 0.
            p.0[DATA + 0x24..DATA + 0x2C].copy_from_slice(&[6, 1, 3, 0, 0, 0, 0, 0]);
            p.u32(DATA + 0x124, 1);
            p.u32(DATA + 0x134, 1 << 1); // Perspective centre.
            p.u32(DATA + 0x13C, 0xF);
            for mrt in 0..8 {
                p.u32(DATA + 0x14C + mrt * 404, u32::MAX);
            }
        }
    }
    p.0.extend(code.iter().flat_map(|w| w.to_le_bytes()));

    let mut fssm = b"FSSM".to_vec();
    fssm.extend(0x101u32.to_le_bytes());
    fssm.extend((p.0.len() as u64).to_le_bytes());
    fssm.extend(&p.0);
    let packed = zlib_stored(&fssm);

    let mut part = Bytes(vec![0; 0x30]);
    part.u32(0, if matches!(stage, Stage::Vertex) { 0x1_0066 } else { 0x66 });
    part.0[8..12].copy_from_slice(b"DXIL");
    part.u32(12, 0x106);
    part.0[0x18..0x1C].copy_from_slice(b"XDAT");
    part.u32(0x1C, 1);
    part.u32(0x20, 0x24);
    part.u32(0x24, 0x0D);
    part.u32(0x28, 0x30);
    part.u32(0x2C, 24 + packed.len() as u32);
    part.0.extend(b"XBCH");
    part.0.extend(3u32.to_le_bytes());
    part.0.extend((packed.len() as u64).to_le_bytes());
    part.0.extend((fssm.len() as u64).to_le_bytes());
    part.0.extend(packed);
    part.0.resize(part.0.len().next_multiple_of(4), 0);
    let dwords = part.0.len() as u32 / 4;
    part.u32(4, dwords);

    let parts: [(&[u8; 4], &[u8]); 3] = [(b"ISG1", isg), (b"OSG1", osg), (b"DXIL", &part.0)];
    let mut c = Bytes(vec![0; 0x20 + 4 * parts.len()]);
    c.0[..4].copy_from_slice(b"DXBC");
    c.u32(0x14, 1);
    c.u32(0x1C, parts.len() as u32);
    for (i, (name, data)) in parts.iter().enumerate() {
        let at = c.0.len() as u32;
        c.u32(0x20 + 4 * i, at);
        c.0.extend(*name);
        c.0.extend((data.len() as u32).to_le_bytes());
        c.0.extend(*data);
    }
    let size = c.0.len() as u32;
    c.u32(0x18, size);
    c.0
}

/// A zlib stream of stored blocks: no compressor needed.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let count = data.chunks(0xFFFF).count();
    for (i, chunk) in data.chunks(0xFFFF).enumerate() {
        out.push(u8::from(i + 1 == count));
        out.extend((chunk.len() as u16).to_le_bytes());
        out.extend((!(chunk.len() as u16)).to_le_bytes());
        out.extend(chunk);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    out.extend((b << 16 | a).to_be_bytes());
    out
}

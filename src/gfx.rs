//! The few graphics calls the title makes, by their slot in the function
//! tables larp implements (`larp-gpu`: `device.rs`, `list.rs`, `queue.rs`).
use std::ffi::c_void;
use std::ptr::{null, null_mut};

pub type Obj = *mut c_void;
pub type Guid = [u8; 16];

const fn guid(a: u32, b: u16, c: u16, d: [u8; 8]) -> Guid {
    let (a, b, c) = (a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes());
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]
}
const DEVICE11: Guid = guid(0x5405c344, 0xd457, 0x444e, [0xb4, 0xdd, 0x23, 0x66, 0xe4, 0x5a, 0xee, 0x39]);
const QUEUE: Guid = guid(0x0ec870a6, 0x5d7e, 0x4c22, [0x8c, 0xfc, 0x5b, 0xaa, 0xe0, 0x76, 0x16, 0xed]);
const ALLOCATOR: Guid = guid(0x6102dee4, 0xaf59, 0x4b09, [0xb9, 0x99, 0xb4, 0x4d, 0x73, 0xf0, 0x9b, 0x24]);
const LIST: Guid = guid(0x5b160d0f, 0xac1b, 0x4185, [0x8b, 0xa8, 0xb3, 0xae, 0x42, 0xa5, 0xa4, 0x55]);
const FENCE: Guid = guid(0x0a753dcf, 0xc4d8, 0x4b91, [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76]);
const RESOURCE: Guid = guid(0x696442be, 0xa72e, 0x4059, [0xbc, 0x79, 0x5b, 0x5c, 0x98, 0x04, 0x0f, 0xad]);
const PIPELINE: Guid = guid(0x765a30f3, 0xf624, 0x4c6f, [0xa8, 0x28, 0xac, 0xe9, 0x48, 0x62, 0x24, 0x45]);
const DESCRIPTORS: Guid = guid(0x8efb471d, 0x616c, 0x4f49, [0x90, 0xf7, 0x12, 0x7b, 0xb7, 0x63, 0xfa, 0x51]);
const ROOT: Guid = guid(0xc54a6b66, 0x72df, 0x4ee8, [0x8b, 0xe5, 0xa9, 0x46, 0xa1, 0x42, 0x92, 0x14]);

#[link(name = "d3d12_xs", kind = "raw-dylib")]
unsafe extern "system" {
    fn D3D12XboxCreateDevice(adapter: *const c_void, parameters: *const u32, iid: *const Guid, out: *mut Obj) -> i32;
    fn D3D12SerializeRootSignature(desc: *const c_void, version: u32, blob: *mut Obj, error: *mut Obj) -> i32;
    /// Not the console's: how a title built from source tells larp a table's layout
    /// (`larp-own-title.patch`).
    fn LarpDescribeTable(table: u64, layout: *const Layout);
}

/// A table layout as larp reads it: slots at +8, shader views at +11, from +24 a word for
/// each view with its slot in bits 16 to 25.
#[repr(C, align(8))]
struct Layout([u8; 32]);
static ONE_VIEW: Layout = {
    let mut l = [0; 32];
    l[8] = 1;
    l[11] = 1;
    Layout(l)
};
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn VirtualAlloc(address: *const c_void, size: usize, kind: u32, protect: u32) -> *mut u8;
    fn VirtualFree(address: *mut u8, size: usize, kind: u32) -> i32;
}

/// Calls method `$slot` of `$this`.
macro_rules! call {
    ($this:expr, $slot:expr, ($($t:ty),*) -> $r:ty, $($a:expr),*) => {{
        let this: Obj = $this;
        let table = *this.cast::<*const usize>();
        let f: unsafe extern "system" fn(Obj, $($t),*) -> $r = std::mem::transmute(*table.add($slot));
        f(this, $($a),*)
    }};
}

fn check(what: &str, hr: i32) {
    if hr < 0 {
        println!("bench: {what} failed: {hr:#010x}");
        std::process::exit(3);
    }
}

/// Committed memory, below 4 GiB if `low` (descriptor tables are 32-bit addresses).
pub fn memory(size: usize, low: bool) -> *mut u8 {
    const COMMIT_RESERVE: u32 = 0x3000;
    const READ_WRITE: u32 = 4;
    if low {
        for hint in (0x1000_0000usize..0xF000_0000).step_by(0x0100_0000) {
            // SAFETY: a fresh allocation at a hint; null when taken.
            let p = unsafe { VirtualAlloc(hint as *const c_void, size, COMMIT_RESERVE, READ_WRITE) };
            if !p.is_null() {
                return p;
            }
        }
    }
    // SAFETY: a fresh allocation.
    let p = unsafe { VirtualAlloc(null(), size, COMMIT_RESERVE, READ_WRITE) };
    assert!(!p.is_null(), "no memory");
    p
}

/// Gives `size` bytes at `at` (whole pages from [`memory`]) pages, or takes them away: larp
/// takes a texture level without pages for one that is not streamed in yet.
pub fn pages(at: *mut u8, size: usize, there: bool) {
    const COMMIT: u32 = 0x1000;
    const DECOMMIT: u32 = 0x4000;
    // SAFETY: the caller's own pages, which it does not read while they are gone.
    let ok = unsafe {
        if there { !VirtualAlloc(at.cast(), size, COMMIT, 4).is_null() } else { VirtualFree(at, size, DECOMMIT) != 0 }
    };
    assert!(ok, "pages not changed");
}

pub const VIEW: u64 = 32;

pub struct Target {
    pub resource: Obj,
    pub view: u64,
}

pub struct Gfx {
    pub device: Obj,
    pub queue: Obj,
    pub root: Obj,
    pub views: Obj,
    pub views_at: u64,
    pub samplers: Obj,
    pub samplers_at: u64,
    pub width: u32,
    pub height: u32,
}

/// 14 words of a 2D texture's description.
fn texture(width: u32, height: u32, mips: u32, flags: u32) -> [u32; 14] {
    [3, 0, 0, 0, width, 0, height, 1 | mips << 16, 28, 1, 0, 0, flags, 0]
}

fn descriptors(device: Obj, kind: u32, count: u32, stride: usize, visible: bool) -> (Obj, u64) {
    let size = count as usize * stride;
    let at = if visible { memory(size, true) } else { null_mut() };
    #[repr(C)]
    struct Desc([u32; 4], u64, u64);
    let desc = Desc([kind, count, u32::from(visible), 0], at as u64, size as u64);
    let mut heap = null_mut();
    // SAFETY: layouts as larp reads them.
    unsafe {
        check("descriptor heap", call!(device, 14, (*const Desc, *const Guid, *mut Obj) -> i32, &desc, &DESCRIPTORS, &mut heap));
        (heap, call!(heap, 9, () -> u64,))
    }
}

impl Gfx {
    pub fn new(width: u32, height: u32, views: u32) -> Gfx {
        // SAFETY: every call matches the method larp has at that slot.
        unsafe {
            let parameters = [0x0002_0004u32; 1].into_iter().chain([0; 63]).collect::<Vec<_>>();
            let mut device = null_mut();
            check("device", D3D12XboxCreateDevice(null(), parameters.as_ptr(), &DEVICE11, &mut device));
            let mut queue = null_mut();
            let desc = [0u32; 4];
            check("queue", call!(device, 8, (*const u32, *const Guid, *mut Obj) -> i32, desc.as_ptr(), &QUEUE, &mut queue));
            let root = root_signature(device);
            let (views, views_at) = descriptors(device, 0, views, VIEW as usize, true);
            let (samplers, samplers_at) = descriptors(device, 1, 1, 16, true);
            let f = f32::to_bits;
            // The console's own description: linear filters, wrapped, all levels.
            // (larp reads a plain description from the wrong address, see README.)
            let mut sampler = [0u32; 27];
            sampler[1..4].copy_from_slice(&[1, 1, 1]);
            sampler[6..9].copy_from_slice(&[1, 1, 1]);
            sampler[10] = f(1000.0);
            sampler[13] = 1;
            sampler[16] = 1;
            call!(device, 61, (*const u32, u64) -> (), sampler.as_ptr(), samplers_at);
            Gfx { device, queue, root, views, views_at, samplers, samplers_at, width, height }
        }
    }

    pub fn target(&self) -> Target {
        // SAFETY: as above.
        unsafe {
            let heap = [1u32, 0, 0, 1, 1];
            let desc = texture(self.width, self.height, 1, 1);
            let mut resource = null_mut();
            check("render target", call!(self.device, 27,
                (*const u32, u32, *const u32, u32, *const c_void, *const Guid, *mut Obj) -> i32,
                heap.as_ptr(), 0, desc.as_ptr(), 0, null(), &RESOURCE, &mut resource));
            let (_, view) = descriptors(self.device, 2, 1, 128, false);
            call!(self.device, 20, (Obj, *const u32, u64) -> (), resource, null(), view);
            Target { resource, view }
        }
    }

    /// `write_mask`: makes pipelines that differ.
    pub fn pipeline(&self, vs: &[u8], ps: &[u8], write_mask: u32) -> Obj {
        let mut s: Vec<u8> = Vec::new();
        let words = |s: &mut Vec<u8>, w: &[u32]| {
            s.extend(w.iter().flat_map(|w| w.to_le_bytes()));
            s.resize(s.len().next_multiple_of(8), 0);
        };
        let pointer = |s: &mut Vec<u8>, kind: u64, p: &[u64]| {
            s.extend(kind.to_le_bytes());
            s.extend(p.iter().flat_map(|p| p.to_le_bytes()));
        };
        pointer(&mut s, 0, &[self.root as u64]);
        pointer(&mut s, 1, &[vs.as_ptr() as u64, vs.len() as u64]);
        pointer(&mut s, 2, &[ps.as_ptr() as u64, ps.len() as u64]);
        let mut blend = vec![8, 0, 0];
        for _ in 0..8 {
            blend.extend([0, 0, 2, 1, 1, 2, 1, 1, 4, write_mask]);
        }
        words(&mut s, &blend);
        words(&mut s, &[9, u32::MAX]);
        words(&mut s, &[10, 3, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
        words(&mut s, &[11, 0, 0, 8, 0, 0, 1, 1, 1, 8, 1, 1, 1, 8]);
        words(&mut s, &[14, 3]);
        words(&mut s, &[15, 28, 0, 0, 0, 0, 0, 0, 0, 1]);
        words(&mut s, &[16, 0]);
        words(&mut s, &[17, 1, 0]);
        let desc = (s.len(), s.as_ptr());
        let desc = [desc.0 as u64, desc.1 as u64];
        let mut out = null_mut();
        // SAFETY: as above.
        unsafe {
            check("pipeline", call!(self.device, 86, (*const u64, *const Guid, *mut Obj) -> i32, desc.as_ptr(), &PIPELINE, &mut out));
        }
        out
    }

    /// The view of a texture in memory of our own, written at table `slot`:
    /// also how a title says that the memory holds new levels.
    pub fn place(&self, slot: u32, at: *const u8, size: u32, mips: u32) {
        let resource = texture(size, size, mips, 0);
        let mut view = [0u32; 16];
        view[..6].copy_from_slice(&[28, 4, 0x1688, 0, 0, mips]);
        view[10] = at as u64 as u32;
        view[11] = (at as u64 >> 32) as u32;
        // SAFETY: as above.
        unsafe {
            call!(self.device, 70, (*const u32, *const u32, u64) -> (), resource.as_ptr(), view.as_ptr(), self.table(slot));
        }
    }

    pub fn table(&self, slot: u32) -> u64 {
        self.views_at + u64::from(slot) * VIEW
    }

    /// A fresh table at slot `to` with the view of slot `from`, described for the bind that follows.
    pub fn fill_table(&self, to: u32, from: u32) -> u64 {
        let table = self.table(to);
        // SAFETY: both slots are in the view heap; the layout is static.
        unsafe {
            call!(self.device, 24, (u32, u64, u64, u32) -> (), 1, table, self.table(from), 0);
            LarpDescribeTable(table, &ONE_VIEW);
        }
        table
    }

    pub fn fence(&self) -> Fence {
        let mut out = null_mut();
        // SAFETY: as above.
        unsafe { check("fence", call!(self.device, 36, (u64, u32, *const Guid, *mut Obj) -> i32, 0, 0, &FENCE, &mut out)) };
        Fence(out)
    }

    pub fn list(&self) -> List {
        let (mut allocator, mut list) = (null_mut(), null_mut());
        // SAFETY: as above.
        unsafe {
            check("allocator", call!(self.device, 9, (u32, *const Guid, *mut Obj) -> i32, 0, &ALLOCATOR, &mut allocator));
            check("list", call!(self.device, 12, (u32, u32, Obj, Obj, *const Guid, *mut Obj) -> i32,
                0, 0, allocator, null_mut(), &LIST, &mut list));
        }
        let list = List { allocator, list };
        list.close();
        list
    }

    pub fn submit(&self, list: &List, fence: &Fence, value: u64) {
        // SAFETY: as above.
        unsafe {
            call!(self.queue, 10, (u32, *const Obj) -> (), 1, &list.list);
            check("signal", call!(self.queue, 16, (Obj, u64) -> i32, fence.0, value));
        }
    }

    pub fn present(&self, target: &Target) {
        #[repr(C)]
        struct Plane(u64, u32, *const Obj, *const u8, *const u8, u32, [u32; 7]);
        let plane = Plane(0, 1, &target.resource, null(), null(), 0, [0; 7]);
        // SAFETY: as above.
        unsafe { check("present", call!(self.queue, 32, (u32, *const Plane, *const u8) -> i32, 1, &plane, null())) };
    }
}

fn root_signature(device: Obj) -> Obj {
    #[repr(C)]
    struct Range([u32; 5]);
    #[repr(C)]
    struct Parameter(u32, u64, u64, u32);
    #[repr(C)]
    struct Desc(u32, *const Parameter, u32, *const c_void, u32);
    let srv = Range([0, 1, 0, 0, 0]);
    let sampler = Range([3, 1, 0, 0, 0]);
    let parameters = [
        Parameter(1, 0, 4, 0),
        Parameter(0, 1, &raw const srv as u64, 0),
        Parameter(0, 1, &raw const sampler as u64, 0),
    ];
    let desc = Desc(3, parameters.as_ptr(), 0, null(), 0);
    let (mut blob, mut error, mut out) = (null_mut(), null_mut(), null_mut());
    // SAFETY: the PC layouts, which larp hands to the system's serializer.
    unsafe {
        check("root signature", D3D12SerializeRootSignature((&raw const desc).cast(), 1, &mut blob, &mut error));
        let data = call!(blob, 3, () -> *const u8,);
        let size = call!(blob, 4, () -> usize,);
        check("root signature object", call!(device, 16, (u32, *const u8, usize, *const Guid, *mut Obj) -> i32,
            0, data, size, &ROOT, &mut out));
    }
    out
}

pub struct Fence(Obj);
impl Fence {
    pub fn wait(&self, value: u64) {
        // SAFETY: a null event blocks until the value is there.
        unsafe { check("fence wait", call!(self.0, 9, (u64, *const c_void) -> i32, value, null())) };
    }
}

pub struct List {
    allocator: Obj,
    list: Obj,
}
impl List {
    pub fn close(&self) {
        // SAFETY: one of our lists, here and below.
        unsafe { check("close", call!(self.list, 9, () -> i32,)) };
    }
    pub fn begin(&self, g: &Gfx, target: &Target, clear: [f32; 4]) {
        let l = self.list;
        // SAFETY: as above.
        unsafe {
            check("allocator reset", call!(self.allocator, 8, () -> i32,));
            check("reset", call!(l, 10, (Obj, Obj) -> i32, self.allocator, null_mut()));
            self.barrier(target, 0, 4);
            call!(l, 50, (u32, *const u64, i32, *const u64) -> (), 1, &target.view, 0, null());
            call!(l, 52, (u64, *const [f32; 4], u32, *const c_void) -> (), target.view, &clear, 0, null());
            let viewport = [0.0f32, 0.0, g.width as f32, g.height as f32, 0.0, 1.0];
            call!(l, 21, (u32, *const f32) -> (), 1, viewport.as_ptr());
            let scissor = [0, 0, g.width, g.height];
            call!(l, 22, (u32, *const u32) -> (), 1, scissor.as_ptr());
            call!(l, 20, (u32) -> (), 4);
            let heaps = [g.views, g.samplers];
            call!(l, 32, (u32, *const Obj) -> (), 2, heaps.as_ptr());
            call!(l, 34, (Obj) -> (), g.root);
            self.table(2, g.samplers_at);
        }
    }
    pub fn end(&self, target: &Target) {
        self.barrier(target, 4, 0);
        self.close();
    }
    fn barrier(&self, target: &Target, before: u32, after: u32) {
        #[repr(C)]
        struct Barrier(u32, u32, Obj, u32, u32, u32);
        let b = Barrier(0, 0, target.resource, u32::MAX, before, after);
        // SAFETY: as above.
        unsafe { call!(self.list, 26, (u32, *const Barrier) -> (), 1, &b) };
    }
    pub fn pipeline(&self, p: Obj) {
        // SAFETY: as above.
        unsafe { call!(self.list, 25, (Obj) -> (), p) };
    }
    pub fn table(&self, parameter: u32, at: u64) {
        // SAFETY: as above.
        unsafe { call!(self.list, 36, (u32, u64) -> (), parameter, at) };
    }
    pub fn constants(&self, values: &[f32; 4]) {
        // SAFETY: as above.
        unsafe { call!(self.list, 40, (u32, u32, *const f32, u32) -> (), 0, 4, values.as_ptr(), 0) };
    }
    pub fn draw(&self, vertices: u32) {
        // SAFETY: as above.
        unsafe { call!(self.list, 12, (u32, u32, u32, u32) -> (), vertices, 1, 0, 0) };
    }
}

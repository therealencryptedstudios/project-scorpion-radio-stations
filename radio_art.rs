use crate::callhook;
use anyhow::Result;
use std::{
    cell::RefCell,
    sync::atomic::{AtomicI32, AtomicU64, AtomicUsize, Ordering},
};

pub const ICON: u64 = 0xa6b0_53fa_2248_ab4f;
static BASE: AtomicUsize = AtomicUsize::new(0);
static DONOR: AtomicU64 = AtomicU64::new(0);
static TEXTURE: AtomicUsize = AtomicUsize::new(0);
static REQUEST: AtomicI32 = AtomicI32::new(-1);
static AFTER: AtomicUsize = AtomicUsize::new(0);
static IMAGE: &[u8] = include_bytes!(env!("SCORPION_RADIO_ART"));
thread_local! { static DRAW: RefCell<Vec<(u64, bool)>> = const { RefCell::new(Vec::new()) }; }

pub const CHECKS: &[(usize, &[u8])] = &[
    (0x4f6_6960, &[0x56, 0x48, 0x83, 0xec, 0x20]),
    (0x403_7a10, &[0x41, 0x56, 0x56, 0x57, 0x53]),
    (0x403_7a8b, &[0xe8, 0x90, 0xf4, 0xff, 0xff]),
    (
        0x274_dd60,
        &[
            0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x48, 0xc7, 0x02,
            0xff, 0xff, 0xff, 0xff, 0x49, 0x83,
        ],
    ),
    (
        0x1b_d1f0,
        &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28,
        ],
    ),
    (
        0x3c_9020,
        &[0x56, 0x48, 0x83, 0xec, 0x20, 0x80, 0x79, 0x0f, 0x00],
    ),
    (
        0x4f6_6800,
        &[0x89, 0xc8, 0x48, 0x8b, 0x0d, 0x27, 0x85, 0xa9, 0x04],
    ),
    (0x2a_f0cd, &[0x48, 0x8b, 0x05, 0x34, 0x3e, 0x89, 0x0a]),
    (0x289_9805, &[0x48, 0x8b, 0x0d, 0x44, 0xbc, 0x03, 0x05]),
];

pub unsafe fn install(base: usize) -> Result<()> {
    BASE.store(base, Ordering::Release);
    AFTER.store(callhook::after_stub(after_image)?, Ordering::Release);
    unsafe {
        callhook::hook_entry(base + 0x4f6_6960, CHECKS[0].1, before_asset)?;
        callhook::hook_entry(base + 0x403_7a10, CHECKS[1].1, before_image)?;
        callhook::redirect_call(base + 0x403_7a8b, base + 0x403_6f20, before_draw)?;
    }
    Ok(())
}

pub fn donor(key: u64) {
    DONOR.store(key, Ordering::Release);
}
pub fn reset() {
    TEXTURE.store(0, Ordering::Release);
    REQUEST.store(-1, Ordering::Release);
}
unsafe extern "C" fn before_asset(regs: *mut callhook::Regs) {
    let r = unsafe { &mut *regs };
    let donor = DONOR.load(Ordering::Acquire);
    if r.rcx == ICON && donor != 0 {
        r.rcx = donor;
    }
}
unsafe extern "C" fn before_image(regs: *mut callhook::Regs) {
    let r = unsafe { &mut *regs };
    let custom = r.r8 == ICON;
    DRAW.with(|s| s.borrow_mut().push((r.ret, custom)));
    r.ret = AFTER.load(Ordering::Acquire) as u64;
    if custom {
        unsafe {
            prepare();
        }
    }
}
unsafe extern "C" fn after_image(_result: u64, ret: *mut u64) {
    if let Some((original, _)) = DRAW.with(|s| s.borrow_mut().pop()) {
        unsafe {
            ret.write(original);
        }
    }
}
unsafe extern "C" fn before_draw(regs: *mut callhook::Regs) {
    if !DRAW.with(|s| s.borrow().last().is_some_and(|v| v.1)) {
        return;
    }
    let texture = TEXTURE.load(Ordering::Acquire);
    if texture != 0 {
        unsafe {
            (*regs).rdx = texture as u64;
        }
    }
}

unsafe fn read<T: Copy>(at: usize) -> T {
    unsafe { (at as *const T).read_unaligned() }
}
#[repr(C, align(16))]
struct Request([u8; 64]);
pub(super) unsafe fn prepare() {
    let base = BASE.load(Ordering::Acquire);
    if TEXTURE.load(Ordering::Acquire) != 0 {
        return;
    }
    let mgr = unsafe { read::<usize>(base + 0x78d_5450) };
    if mgr < 0x10000 {
        return;
    }
    let id = REQUEST.load(Ordering::Acquire);
    if id == -2 {
        return;
    }
    if id < 0 {
        let hash: unsafe extern "win64" fn(u32, *const u8) -> u64 =
            unsafe { std::mem::transmute(base + 0x4f6_6800) };
        let assign: unsafe extern "win64" fn(*mut u8, *const u8, u64) =
            unsafe { std::mem::transmute(base + 0x1b_d1f0) };
        let request: unsafe extern "win64" fn(usize, *mut i32, *mut u8) -> u32 =
            unsafe { std::mem::transmute(base + 0x274_dd60) };
        let free: unsafe extern "win64" fn(*mut u8) =
            unsafe { std::mem::transmute(base + 0x3c_9020) };
        let name = b"scorpion_redcore_radio_pixels\0";
        let mut req = Request([0; 64]);
        req.0[..8].copy_from_slice(&unsafe { hash(2, name.as_ptr()) }.to_le_bytes());
        req.0[24..32].copy_from_slice(&(IMAGE.as_ptr() as usize).to_le_bytes());
        req.0[32..36].copy_from_slice(&(IMAGE.len() as u32).to_le_bytes());
        req.0[36..40].copy_from_slice(&1u32.to_le_bytes());
        req.0[40] = 1;
        let mut new_id = -1;
        unsafe {
            assign(
                req.0.as_mut_ptr().add(8),
                name.as_ptr(),
                (name.len() - 1) as u64,
            );
        }
        let result = unsafe { request(mgr, &mut new_id, req.0.as_mut_ptr()) };
        unsafe {
            free(req.0.as_mut_ptr().add(8));
        }
        REQUEST.store(
            if matches!(result, 4 | 9) && new_id >= 0 {
                new_id
            } else {
                -2
            },
            Ordering::Release,
        );
        println!("custom radio: logo texture request {new_id}, result {result}");
        return;
    }
    let count = unsafe { read::<u32>(mgr + 15260) };
    let records = unsafe { read::<usize>(mgr + 15264) };
    if id as u32 >= count || records < 0x10000 {
        return;
    }
    let record = records + 264 * id as usize;
    let state = unsafe { read::<u32>(record) };
    if matches!(state, 6 | 7 | 10) {
        REQUEST.store(-2, Ordering::Release);
        return;
    }
    if state != 9 {
        return;
    }
    let slot = unsafe { read::<u32>(record + 144) } & 0x3f_ffff;
    let store = base + 0xab4_2e88;
    if slot >= unsafe { read::<u32>(store + 68) } {
        return;
    }
    let slots = unsafe { read::<usize>(store + 56) };
    let stride = unsafe { read::<u32>(store + 64) } as usize;
    if slots < 0x10000 || stride < 8 {
        return;
    }
    let dictionary = unsafe { read::<usize>(slots + stride * slot as usize) };
    if dictionary < 0x10000 || unsafe { read::<u16>(dictionary + 0x38) } == 0 {
        return;
    }
    let values = unsafe { read::<usize>(dictionary + 0x30) };
    if values < 0x10000 {
        return;
    }
    let texture = unsafe { read::<usize>(values) };
    if texture < 0x10000 {
        return;
    }
    if unsafe { read::<u16>(texture + 0x38) } != 256
        || unsafe { read::<u16>(texture + 0x3a) } != 256
    {
        return;
    }
    TEXTURE.store(texture, Ordering::Release);
    println!("custom radio: RedCore wheel logo ready");
}

#[cfg(test)]
mod tests {
    use super::*;
    fn regs() -> callhook::Regs {
        callhook::Regs {
            r11: 0,
            r10: 0,
            r9: 0,
            r8: 0,
            rdx: 17,
            rcx: 0,
            rax: 0,
            flags: 0,
            ret: 0,
        }
    }
    #[test]
    fn logo_alias_and_draw_are_scoped_to_the_custom_entry() {
        DONOR.store(123, Ordering::Release);
        TEXTURE.store(456, Ordering::Release);
        let mut r = regs();
        r.rcx = ICON;
        unsafe {
            before_asset(&mut r);
        }
        assert_eq!(r.rcx, 123);
        r.rcx = 124;
        unsafe {
            before_asset(&mut r);
            before_draw(&mut r);
        }
        assert_eq!(r.rcx, 124);
        assert_eq!(r.rdx, 17);
        DRAW.with(|s| s.borrow_mut().push((0, true)));
        unsafe {
            before_draw(&mut r);
        }
        assert_eq!(r.rdx, 456);
        DRAW.with(|s| s.borrow_mut().clear());
        DONOR.store(0, Ordering::Release);
        TEXTURE.store(0, Ordering::Release);
    }
    #[test]
    fn embedded_logo_has_the_expected_dds_layout() {
        assert_eq!(&IMAGE[..4], b"DDS ");
        assert_eq!(u32::from_le_bytes(IMAGE[12..16].try_into().unwrap()), 256);
        assert_eq!(u32::from_le_bytes(IMAGE[16..20].try_into().unwrap()), 256);
        assert_eq!(IMAGE.len(), 128 + 256 * 256 * 4);
    }
}

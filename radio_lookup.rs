use std::sync::atomic::{AtomicUsize, Ordering};
use crate::menu_text;
fn within(size:usize,rva:usize,len:usize)->bool{rva.checked_add(len).is_some_and(|end|end<=size)}
pub unsafe fn install(base:usize,size:usize)->anyhow::Result<()> {
    menu_text::LOOKUP_IMAGE.store(base,Ordering::Release);
    unsafe { redirect(base,size,0x375_8453,[0xe8,0xb8,0x79,0xda,0xfc],0x4ff_e10,
      [0x56,0x48,0x83,0xec,0x20,0x89,0xc8,0xf7],&menu_text::ORIGINAL_LOOKUP,menu_text::lookup as *const () as usize) }
      .map_err(anyhow::Error::msg)
}
unsafe fn redirect(
    base: usize,
    size: usize,
    call_rva: usize,
    call_bytes: [u8; 5],
    entry_rva: usize,
    entry_head: [u8; 8],
    original: &AtomicUsize,
    handler: usize,
) -> Result<(), &'static str> {
    if !within(size, call_rva, call_bytes.len()) || !within(size, entry_rva, entry_head.len()) {
        return Err("outside the image");
    }
    let site = base + call_rva;
    let call = unsafe { std::slice::from_raw_parts(site as *const u8, call_bytes.len()) };
    if call != call_bytes {
        return Err("the call is not the one expected");
    }
    let head =
        unsafe { std::slice::from_raw_parts((base + entry_rva) as *const u8, entry_head.len()) };
    if head != entry_head {
        return Err("the function is not the one expected");
    }
    original.store(base + entry_rva, Ordering::Release);
    let Some(stub) = place_stub(site, handler) else {
        return Err("no memory for its stub within reach of the image");
    };
    let Some(call) = encode_call(site, stub) else {
        return Err("its stub is out of reach");
    };
    if !unsafe { write_code(site, &call) } {
        return Err("Windows would not make it writable");
    }
    Ok(())
}

fn encode_call(site: usize, target: usize) -> Option<[u8; 5]> {
    let rel = i32::try_from(target as i64 - (site as i64 + 5)).ok()?;
    let [a, b, c, d] = rel.to_le_bytes();
    Some([0xe8, a, b, c, d])
}

fn stub(handler: u64) -> [u8; 16] {
    let mut code = [0xcc; 16];
    code[..2].copy_from_slice(&[0x48, 0xb8]);
    code[2..10].copy_from_slice(&handler.to_le_bytes());
    code[10..12].copy_from_slice(&[0xff, 0xe0]);
    code
}

fn place_stub(at: usize, handler: usize) -> Option<usize> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
        VirtualAlloc, VirtualFree, VirtualProtect,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    const PAGE: usize = 0x1000;
    let code = stub(handler as u64);
    (0x10_0000..0x7000_0000).step_by(0x10_0000).find_map(|d| {
        [at.checked_sub(d), at.checked_add(d)]
            .into_iter()
            .flatten()
            .find_map(|place| {
                let got = unsafe {
                    VirtualAlloc(
                        place as *const _,
                        PAGE,
                        MEM_COMMIT | MEM_RESERVE,
                        PAGE_EXECUTE_READWRITE,
                    )
                } as usize;
                if got == 0 {
                    return None;
                }
                if encode_call(at, got).is_none() {
                    unsafe { VirtualFree(got as *mut _, 0, MEM_RELEASE) };
                    return None;
                }
                unsafe {
                    std::ptr::copy_nonoverlapping(code.as_ptr(), got as *mut u8, code.len());
                    let mut old = 0;
                    VirtualProtect(got as *const _, PAGE, PAGE_EXECUTE_READ, &mut old);
                    FlushInstructionCache(GetCurrentProcess(), got as *const _, code.len());
                }
                Some(got)
            })
    })
}

unsafe fn write_code(at: usize, bytes: &[u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut old = 0;
    unsafe {
        if VirtualProtect(
            at as *const _,
            bytes.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        ) == 0
        {
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
        let restored = VirtualProtect(at as *const _, bytes.len(), old, &mut old) != 0;
        let flushed = FlushInstructionCache(GetCurrentProcess(), at as *const _, bytes.len()) != 0;
        restored && flushed
    }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn mismatched_call_and_callee_leave_memory_and_original_untouched() {
        for valid_call in [false,true] {
            let mut image=[0u8;64];
            let call=[0xe8,1,2,3,4];
            if valid_call {image[4..9].copy_from_slice(&call);}
            let before=image;
            let original=AtomicUsize::new(0);
            let result=unsafe {redirect(image.as_mut_ptr() as usize,image.len(),4,call,16,[0x56;8],&original,1)};
            assert!(result.is_err());assert_eq!(image,before);
            assert_eq!(original.load(Ordering::Acquire),0);
        }
    }
    #[test] fn out_of_image_refuses_before_reading_any_pointer() {
        let original=AtomicUsize::new(0);
        assert!(unsafe{redirect(0,0,4,[0;5],16,[0;8],&original,1)}.is_err());
    }
}

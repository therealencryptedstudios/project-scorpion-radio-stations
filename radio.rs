use crate::{callhook, menu_text};
use anyhow::{Context, Result, bail};
use scorpion_radio_runtime::{Config, Decoder, ring::Frame};
use std::{
    cell::{RefCell, UnsafeCell},
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
};

const INIT_CALL: usize = 0x5c0_f049;
const INIT: usize = 0x1df_f060;
const LOCK_STATION: usize = 0x246_0ab0;
const QUERY_TRACK_LIST_CALL: usize = 0x4bf_6716;
const QUERY_TRACK_LIST: usize = 0x4c0_6480;
const ADD_TRACK_LIST: usize = 0x4c1_0370;
const MEDIA_PLAYER: u32 = 0x4854_8c26;
const SNIPER_OF_LA_PERLE: u32 = 0xf86c_6b86;
const HAITIAN_MIXTAPE: u32 = menu_text::joaat("hidden_radio_haitian_mixtape");
const SNIPER_LABEL: u32 = 0x01d9_1b6e;
const SNIPER_ART: u64 = 0x10a9_99ef_905e_45be;
const FREE: usize = 0x4d9_c130;
const MUD_CLUB: u32 = menu_text::joaat("radio_mudclub");
const VAULT: u32 = menu_text::joaat("radio_the_vault");
const WAVE_VTABLE: usize = 0x65f_4e20;
const GENERATE: usize = 0x3_4eb0;
const CTOR: usize = 0x198_4410;
const START: usize = 0x242_ecb0;
const ALLOC: usize = 0x4f9_7130;
const NAME: u32 = menu_text::joaat("radio_redcore_web");
pub(super) const TRACK: u32 = menu_text::joaat("radio_redcore_track");
pub(super) const ARTIST: u32 = menu_text::joaat("radio_redcore_artist");
pub(super) static TRACK_KEY: AtomicU32 = AtomicU32::new(TRACK);
pub(super) static ARTIST_KEY: AtomicU32 = AtomicU32::new(ARTIST);
static TRACK_AFTER: AtomicUsize = AtomicUsize::new(0);
thread_local! { static TEXT_RETURNS: RefCell<Vec<(u64, usize, u32)>> = const { RefCell::new(Vec::new()) }; }
static NATIVE_STATIONS: AtomicBool = AtomicBool::new(false);
static BASE: AtomicUsize = AtomicUsize::new(0);
static STATION: AtomicUsize = AtomicUsize::new(0);
static AFTER: AtomicUsize = AtomicUsize::new(0);
static MIXER: AtomicUsize = AtomicUsize::new(0);
static BUSY: AtomicBool = AtomicBool::new(false);
static HITS: AtomicU64 = AtomicU64::new(0);
static TARGET_ID: AtomicUsize = AtomicUsize::new(usize::MAX);
struct AudioGuard;
impl Drop for AudioGuard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}
thread_local! {static RETURNS:RefCell<Vec<(u64,usize)>>=const{RefCell::new(Vec::new())};}
struct Mixer {
    decoder: Decoder,
    block: [Frame; 256],
    tick: u32,
    valid: bool,
}
struct SharedMixer(UnsafeCell<Mixer>);
unsafe impl Sync for SharedMixer {}

fn config_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join("ScorpionRuntime/Radio/station.json"))
}

pub unsafe fn install(base: usize, size: usize) -> Result<()> {
    if std::env::var("SCORPION_NATIVE_RADIO").as_deref() == Ok("1") {
        return unsafe { install_native_stations(base, size) };
    }
    let Some(path) = config_path().filter(|p| p.is_file()) else {
        return Ok(());
    };
    if BASE.load(Ordering::Acquire) != 0 {
        bail!("already installed");
    }
    if size <= WAVE_VTABLE + 16 {
        bail!("unsupported title image size");
    }
    let checks: &[(usize, &[u8])] = &[
        (0x4c0_bc70, &[0x56, 0x57, 0x48, 0x83, 0xec, 0x38]),
        (0x4c0_bda0, &[0x56, 0x57, 0x48, 0x83, 0xec, 0x38]),
        (0x242_f5c9, &[0xe8, 0x12, 0x11, 0, 0]),
        (INIT_CALL, &[0xe8, 0x12, 0, 0x1f, 0xfc]),
        (
            CTOR,
            &[
                0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38, 0xc5, 0xf8, 0x29, 0x74, 0x24,
                0x20, 0x48,
            ],
        ),
        (
            START,
            &[
                0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x80,
                0, 0,
            ],
        ),
        (ALLOC, &[0xba, 0x10, 0, 0, 0, 0xe9, 0x36, 0x50, 0xe0, 0xff]),
    ];
    for &(rva, expected) in checks.iter().chain(crate::radio_art::CHECKS.iter()) {
        if rva + expected.len() > size
            || unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) }
                != expected
        {
            bail!("unsupported radio code at {rva:#x}");
        }
    }
    if unsafe { ((base + WAVE_VTABLE) as *const usize).read_unaligned() } != base + GENERATE {
        bail!("wave-player vtable differs");
    }
    unsafe { crate::radio_lookup::install(base, size)?; }
    let mut config: Config =
        serde_json::from_slice(&std::fs::read(&path)?).context("radio station configuration")?;
    let directory = path.parent().unwrap();
    if config.ffmpeg.is_relative() {
        config.ffmpeg = directory.join(&config.ffmpeg);
    }
    if let scorpion_radio_runtime::Source::Local { folder, .. } = &mut config.source
        && folder.is_relative()
    {
        *folder = directory.join(&*folder);
    }
    let metadata_url = match &config.source {
        scorpion_radio_runtime::Source::Web { url, .. } => Some(url.clone()),
        _ => None,
    };
    let decoder = Decoder::start(config).map_err(anyhow::Error::msg)?;
    let mixer = Box::new(SharedMixer(UnsafeCell::new(Mixer {
        decoder,
        block: [[0.; 2]; 256],
        tick: 0,
        valid: false,
    })));
    AFTER.store(callhook::after_stub(after_manager)?, Ordering::Release);
    BASE.store(base, Ordering::Release);
    MIXER.store(Box::into_raw(mixer) as usize, Ordering::Release);
    menu_text::provide_global(base, NAME, "RedCore Radio");
    menu_text::provide_global(base, TRACK, "Live web radio");
    menu_text::provide_global(base, ARTIST, "");
    TRACK_AFTER.store(callhook::after_stub(after_text)?, Ordering::Release);
    unsafe {
        crate::radio_art::install(base)?;
        callhook::hook_entry(
            base + 0x4c0_bc70,
            &[0x56, 0x57, 0x48, 0x83, 0xec, 0x38],
            before_track,
        )?;
        callhook::hook_entry(
            base + 0x4c0_bda0,
            &[0x56, 0x57, 0x48, 0x83, 0xec, 0x38],
            before_artist,
        )?;
        callhook::redirect_call(base + INIT_CALL, base + INIT, before_manager)?;
        callhook::redirect_call(base + 0x242_f5c9, base + 0x243_06e0, before_shutdown)?;
    }
    unsafe {
        callhook::patch_bytes(
            base + WAVE_VTABLE,
            &(base + GENERATE).to_le_bytes(),
            &(generate as *const () as usize).to_le_bytes(),
        )?;
    }
    println!("custom radio: radio-wheel station and native mixer hook installed");
    if let Some(url) = metadata_url {
        crate::radio_metadata::start(&url, base);
    }
    let _ = std::thread::Builder::new()
        .name("scorpion-radio-status".into())
        .spawn(|| {
            let mut previous = 0;
            loop {
                std::thread::sleep(std::time::Duration::from_secs(5));
                let hits = HITS.load(Ordering::Relaxed);
                if hits != previous {
                    tracing::info!(
                        blocks = hits,
                        "custom radio: native mixer delivered station blocks"
                    );
                    previous = hits;
                }
            }
        });
    Ok(())
}

unsafe fn before_text(regs: *mut callhook::Regs, key: u32) {
    let r = unsafe { &mut *regs };
    let station = STATION.load(Ordering::Acquire);
    if station == 0 || r.rdx == 0 || r.rcx == 0 {
        return;
    }
    let Some(parent) = menu_text::read_memory(r.rdx as usize + 120, 8) else {
        return;
    };
    if usize::from_le_bytes(parent.try_into().unwrap()) != station {
        return;
    }
    TEXT_RETURNS.with(|s| s.borrow_mut().push((r.ret, r.rcx as usize, key)));
    r.ret = TRACK_AFTER.load(Ordering::Acquire) as u64;
}
unsafe extern "C" fn before_track(regs: *mut callhook::Regs) {
    unsafe {
        before_text(regs, TRACK_KEY.load(Ordering::Acquire));
    }
}
unsafe extern "C" fn before_artist(regs: *mut callhook::Regs) {
    unsafe {
        before_text(regs, ARTIST_KEY.load(Ordering::Acquire));
    }
}
unsafe extern "C" fn after_text(_result: u64, ret: *mut u64) {
    if let Some((original, out, key)) = TEXT_RETURNS.with(|s| s.borrow_mut().pop()) {
        unsafe {
            ret.write(original);
            (out as *mut u32).write_unaligned(key);
        }
    }
}

unsafe extern "C" fn before_shutdown(_regs: *mut callhook::Regs) {
    crate::radio_art::reset();
    STATION.store(0, Ordering::Release);
    TARGET_ID.store(usize::MAX, Ordering::Release);
    while BUSY
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        std::thread::yield_now();
    }
    let _guard = AudioGuard;
    let ptr = MIXER.load(Ordering::Acquire) as *mut SharedMixer;
    if !ptr.is_null() {
        unsafe { &mut *(*ptr).0.get() }.decoder.stop();
    }
}

unsafe fn install_native_stations(base: usize, size: usize) -> Result<()> {
    let call = [0xe8, 0x12, 0, 0x1f, 0xfc];
    let lock = [0x8b, 0x41, 0x01, 0x41, 0x89, 0xc0, 0x41, 0x83, 0xe0, 0x0c];
    let query_call = [0xe8, 0x65, 0xfd, 0, 0];
    let query = [0x56, 0x48, 0x83, 0xec, 0x20, 0x89, 0xd6, 0x89, 0xca];
    let add = [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x30];
    let checks: &[(usize, &[u8])] = &[
        (INIT_CALL, &call),
        (LOCK_STATION, &lock),
        (QUERY_TRACK_LIST_CALL, &query_call),
        (QUERY_TRACK_LIST, &query),
        (ADD_TRACK_LIST, &add),
        (ALLOC, &[0xba, 0x10, 0, 0, 0, 0xe9, 0x36, 0x50, 0xe0, 0xff]),
        (FREE, &[0xe9, 0x1b, 0, 0, 0]),
    ];
    for &(rva, expected) in checks {
        if rva + expected.len() > size
            || unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) }
                != expected
        {
            bail!("unsupported native radio code at {rva:#x}");
        }
    }
    AFTER.store(callhook::after_stub(after_manager)?, Ordering::Release);
    BASE.store(base, Ordering::Release);
    NATIVE_STATIONS.store(true, Ordering::Release);
    unsafe {
        callhook::hook_entry(base + LOCK_STATION, &lock, keep_native_stations_unlocked)?;
        callhook::redirect_call(base + INIT_CALL, base + INIT, before_manager)?;
        callhook::redirect_call(
            base + QUERY_TRACK_LIST_CALL,
            base + QUERY_TRACK_LIST,
            unlock_sniper_of_la_perle,
        )?;
    }
    Ok(())
}

unsafe extern "C" fn unlock_sniper_of_la_perle(regs: *mut callhook::Regs) {
    let regs = unsafe { &*regs };
    if regs.rcx as u32 == MEDIA_PLAYER && regs.rdx as u32 == SNIPER_OF_LA_PERLE {
        unsafe { register_sniper_of_la_perle() };
    }
}

unsafe fn register_sniper_of_la_perle() -> bool {
    let base = BASE.load(Ordering::Acquire);
    let is_unlocked: unsafe extern "system" fn(u32, u32) -> u8 =
        unsafe { std::mem::transmute(base + QUERY_TRACK_LIST) };
    let add_track_list: unsafe extern "system" fn(u32, u32, u32, u32) =
        unsafe { std::mem::transmute(base + ADD_TRACK_LIST) };
    if unsafe { is_unlocked(MEDIA_PLAYER, SNIPER_OF_LA_PERLE) } != 0 {
        return true;
    }
    unsafe { add_track_list(MEDIA_PLAYER, SNIPER_OF_LA_PERLE, 1, 1) };
    let unlocked = unsafe { is_unlocked(MEDIA_PLAYER, SNIPER_OF_LA_PERLE) } != 0;
    if unlocked {
        tracing::info!("native radio: The Sniper of La Perle unlocked in On Demand");
    }
    unlocked
}

unsafe extern "C" fn keep_native_stations_unlocked(regs: *mut callhook::Regs) {
    let regs = unsafe { &mut *regs };
    if regs.rdx as u8 != 0 && regs.rcx != 0 {
        let station = unsafe { read::<u32>(regs.rcx as usize + 8) };
        if matches!(station, MUD_CLUB | VAULT | HAITIAN_MIXTAPE) {
            regs.rdx &= !0xff;
        }
    }
}

unsafe extern "C" fn before_manager(regs: *mut callhook::Regs) {
    let r = unsafe { &mut *regs };
    STATION.store(0, Ordering::Release);
    RETURNS.with(|stack| stack.borrow_mut().push((r.ret, r.rcx as usize)));
    r.ret = AFTER.load(Ordering::Acquire) as u64;
}
unsafe extern "C" fn after_manager(_result: u64, ret: *mut u64) {
    if let Some((previous, manager)) = RETURNS.with(|stack| stack.borrow_mut().pop()) {
        unsafe {
            ret.write(previous);
        }
        if NATIVE_STATIONS.load(Ordering::Acquire) {
            if let Err(error) = unsafe { reveal_native_stations(manager) } {
                eprintln!("native radio: {error:#}");
            }
            if !unsafe { register_sniper_of_la_perle() } {
                tracing::warn!("native radio: The Sniper of La Perle is unavailable at radio startup");
            }
        } else if let Err(error) = unsafe { register(manager) } {
            eprintln!("custom radio: station not registered: {error:#}");
        }
    }
}
unsafe fn read<T: Copy>(at: usize) -> T {
    unsafe { (at as *const T).read_unaligned() }
}
unsafe fn write<T>(at: usize, value: T) {
    unsafe {
        (at as *mut T).write_unaligned(value);
    }
}

unsafe fn reveal_native_stations(manager: usize) -> Result<()> {
    let base = BASE.load(Ordering::Acquire);
    if unsafe { read::<usize>(base + 0xab5_cdf8) } != manager {
        bail!("radio manager identity differs");
    }
    let count = unsafe { read::<u32>(manager + 0x840) } as usize;
    let mut wheel = unsafe { read::<u32>(manager + 0x964) } as usize;
    let metadata = unsafe { read::<usize>(manager + 8) };
    let metadata_count = unsafe { read::<u16>(manager + 16) } as usize;
    if !(1..256).contains(&count) || wheel > count
        || metadata == 0 || !(1..256).contains(&metadata_count)
    {
        bail!("invalid native station table or wheel metadata");
    }

    let mut wheel_hashes = unsafe {
        std::slice::from_raw_parts(metadata as *const u8, metadata_count * 24)
    }
    .chunks_exact(24)
    .map(|row| u32::from_le_bytes(row[..4].try_into().unwrap()))
    .collect::<Vec<_>>();
    let stations = unsafe { std::slice::from_raw_parts_mut((manager + 0x40) as *mut usize, count) };
    for (hash, name) in [
        (VAULT, "The Vault Radio"),
        (MUD_CLUB, "Thrillbilly Mud Club Radio"),
        (HAITIAN_MIXTAPE, "The Sniper of La Perle"),
    ] {
        let station = stations.iter().enumerate().find_map(|(index, &station)| {
            if station == 0 { return None; }
            let asset = unsafe { read::<usize>(station + 0x360) };
            (asset != 0 && unsafe { read::<u32>(asset + 8) } == hash).then_some((index, asset))
        });
        let Some((index, asset)) = station else {
            eprintln!("native radio: {name} has no loaded station");
            continue;
        };
        if !wheel_hashes.contains(&hash) {
            if hash != HAITIAN_MIXTAPE || unsafe { read::<u32>(asset + 60) } == 0 {
                eprintln!("native radio: {name} has no wheel metadata or audio lists");
                continue;
            }
            if let Err(error) = unsafe { append_sniper_metadata(manager, base) } {
                eprintln!("native radio: {name}: {error:#}");
                continue;
            }
            wheel_hashes.push(hash);
        }
        let flags = unsafe { read::<u8>(asset + 1) };
        let mut visible = flags;
        if visible & 0x0c == 4 { visible &= !0x0c; }
        if visible & 0x30 == 0x10 { visible &= !0x30; }
        if visible != flags {
            unsafe { write(asset + 1, visible) };
        }
        if index >= wheel {
            move_station_to_wheel(stations, wheel, index);
            wheel += 1;
        }
        tracing::info!(station = name, hash = format_args!("{hash:08x}"), "native radio: in wheel");
    }
    unsafe {
        write(manager + 0x964, wheel as u32);
        write(manager + 0x978, 1u8);
    }
    Ok(())
}

unsafe fn append_sniper_metadata(manager: usize, base: usize) -> Result<()> {
    const ROW_SIZE: usize = 24;
    let data = unsafe { read::<usize>(manager + 8) };
    let len = unsafe { read::<u16>(manager + 16) };
    let capacity = unsafe { read::<u16>(manager + 18) };
    if data == 0 || !(1..255).contains(&len) || (capacity != 0 && capacity < len) {
        bail!("invalid wheel metadata array");
    }
    let new_len = len + 1;
    let mut destination = data;
    if capacity < new_len {
        let allocate: unsafe extern "system" fn(usize) -> usize =
            unsafe { std::mem::transmute(base + ALLOC) };
        destination = unsafe { allocate(usize::from(new_len) * ROW_SIZE) };
        if destination == 0 {
            bail!("could not allocate wheel metadata");
        }
        unsafe {
            std::ptr::copy_nonoverlapping(
                data as *const u8,
                destination as *mut u8,
                usize::from(len) * ROW_SIZE,
            );
        }
    }
    let row = destination + usize::from(len) * ROW_SIZE;
    unsafe {
        std::ptr::write_bytes(row as *mut u8, 0, ROW_SIZE);
        write(row, HAITIAN_MIXTAPE);
        write(row + 4, SNIPER_LABEL);
        write(row + 8, SNIPER_ART);
        if destination != data {
            write(manager + 8, destination);
            write(manager + 18, new_len);
        }
        write(manager + 16, new_len);
    }
    if destination != data && capacity != 0 {
        let release: unsafe extern "system" fn(usize, usize) =
            unsafe { std::mem::transmute(base + FREE) };
        unsafe { release(data, usize::from(capacity) * ROW_SIZE) };
    }
    Ok(())
}

unsafe fn register(manager: usize) -> Result<()> {
    let base = BASE.load(Ordering::Acquire);
    if unsafe { read::<usize>(base + 0xab5_cdf8) } != manager {
        bail!("radio manager identity differs");
    }
    let count = unsafe { read::<u32>(manager + 0x840) } as usize;
    let wheel = unsafe { read::<u32>(manager + 0x964) } as usize;
    if !(1..256).contains(&count) || wheel == 0 || wheel > count {
        bail!("invalid station counts {count}/{wheel}");
    }
    let mut target = None;
    let mut maximum_order = 0u32;
    for index in 0..count {
        let station = unsafe { read::<usize>(manager + 0x40 + index * 8) };
        if station == 0 {
            continue;
        }
        let asset = unsafe { read::<usize>(station + 0x360) };
        if asset == 0 {
            continue;
        }
        if index < wheel {
            maximum_order = maximum_order.max(unsafe { read::<u32>(asset + 12) });
        }
        if unsafe { read::<u32>(asset + 8) } == MUD_CLUB {
            target = Some((index, station, asset));
        }
    }
    let (index, station, asset) = target.context("native radio carrier station is missing")?;
    if index < wheel {
        bail!("native radio carrier is already a visible station");
    }
    let metadata = unsafe { read::<usize>(manager + 8) };
    let metadata_count = unsafe { read::<u16>(manager + 16) } as usize;
    if metadata == 0 || !(1..256).contains(&metadata_count) {
        bail!("radio-wheel metadata is unavailable");
    }
    let rows = unsafe { std::slice::from_raw_parts(metadata as *const u8, metadata_count * 24) };
    let row_index = rows
        .chunks_exact(24)
        .position(|row| u32::from_le_bytes(row[..4].try_into().unwrap()) == MUD_CLUB)
        .context("native radio carrier metadata is missing")?;
    let row = metadata + row_index * 24;
    crate::radio_art::donor(unsafe { read::<u64>(row + 8) });
    let flags = unsafe { read::<u32>(asset + 1) };
    let order = maximum_order
        .checked_add(1000)
        .context("radio wheel order overflow")?;
    unsafe {
        write(asset + 1, flags & !0x30);
        write(asset + 12, order);
        write(row + 4, NAME);
        write(row + 8, crate::radio_art::ICON);
        let stations = std::slice::from_raw_parts_mut((manager + 0x40) as *mut usize, count);
        move_station_to_wheel(stations, wheel, index);
        write(manager + 0x964, (wheel + 1) as u32);
        write(manager + 0x978, 1u8);
    }
    STATION.store(station, Ordering::Release);
    unsafe {
        crate::radio_art::prepare();
    }
    tracing::info!(station = %format_args!("{station:#x}"), native_hash = %format_args!("{MUD_CLUB:08x}"),
        "custom radio: RedCore registered on the native station route");
    Ok(())
}

fn move_station_to_wheel(stations: &mut [usize], wheel: usize, index: usize) -> bool {
    if wheel > index || index >= stations.len() {
        return false;
    }
    stations[wheel..=index].rotate_right(1);
    true
}

#[cfg(test)]
fn metadata_row(rows: &[u8], hash: u32) -> Option<[u8; 24]> {
    rows.chunks_exact(24)
        .find(|row| u32::from_le_bytes(row[..4].try_into().unwrap()) == hash)
        .map(|row| row.try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_carrier_is_moved_without_cloning_or_losing_other_stations() {
        let mut stations = [10, 11, 12, 13, 14];
        assert!(move_station_to_wheel(&mut stations, 2, 4));
        assert_eq!(stations, [10, 11, 14, 12, 13]);
        let unchanged = stations;
        assert!(!move_station_to_wheel(&mut stations, 4, 3));
        assert_eq!(stations, unchanged);
    }
    #[test]
    fn live_track_fields_only_replace_the_custom_stream() {
        let mut station = [0usize; 4];
        let address = station.as_mut_ptr() as usize;
        let mut stream = [0usize; 20];
        stream[15] = address;
        STATION.store(address, Ordering::Release);
        TRACK_AFTER.store(999, Ordering::Release);
        let mut out = 123u32;
        let mut regs = callhook::Regs {
            r11: 0,
            r10: 0,
            r9: 0,
            r8: 0,
            rdx: stream.as_ptr() as u64,
            rcx: (&mut out as *mut u32) as u64,
            rax: 0,
            flags: 0,
            ret: 777,
        };
        unsafe {
            before_track(&mut regs);
        }
        assert_eq!(regs.ret, 999);
        let mut ret = 0;
        unsafe {
            after_text(0, &mut ret);
        }
        assert_eq!(ret, 777);
        assert_eq!(out, TRACK);
        stream[15] = 0;
        std::hint::black_box(&stream);
        regs.ret = 777;
        out = 123;
        unsafe {
            before_artist(&mut regs);
        }
        assert_eq!(regs.ret, 777);
        assert_eq!(out, 123);
        STATION.store(0, Ordering::Release);
    }
    #[test]
    fn wheel_metadata_uses_the_selected_station_and_keeps_its_icon() {
        let mut rows = [0u8; 48];
        rows[..4].copy_from_slice(&7u32.to_le_bytes());
        rows[24..28].copy_from_slice(&9u32.to_le_bytes());
        rows[32..40].copy_from_slice(&0x123456789abcdef0u64.to_le_bytes());
        let row = metadata_row(&rows, 9).unwrap();
        assert_eq!(&row[8..16], &0x123456789abcdef0u64.to_le_bytes());
        assert!(metadata_row(&rows, 11).is_none());
    }
}

unsafe extern "win64" fn generate(wave: usize) -> u8 {
    let base = BASE.load(Ordering::Acquire);
    let original: unsafe extern "win64" fn(usize) -> u8 =
        unsafe { std::mem::transmute(base + GENERATE) };
    let result = unsafe { original(wave) };
    if result == 0 {
        return result;
    }
    if BUSY
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        let id = TARGET_ID.load(Ordering::Acquire);
        if id == usize::MAX || unsafe { read::<u16>(wave + 0x34) } as usize != id {
            return result;
        }
        let output = unsafe { read::<usize>(base + 0xa92_3120) };
        if output == 0 {
            return result;
        }
        let buffers = unsafe { read::<usize>(output + 0x28) };
        let channels = unsafe { read::<u16>(wave + 0x78) } as usize;
        if buffers != 0 && (1..=8).contains(&channels) {
            for channel in 0..channels {
                let slot = unsafe { read::<u16>(wave + 8 + 2 * channel) };
                if slot != u16::MAX {
                    unsafe {
                        std::ptr::write_bytes((buffers + slot as usize * 1024) as *mut u8, 0, 1024);
                    }
                }
            }
        }
        return result;
    }
    let _guard = AudioGuard;
    let station = STATION.load(Ordering::Acquire);
    if result == 0 || station == 0 {
        return result;
    }
    let id = unsafe { read::<u16>(station + 8) };
    if id == u16::MAX || unsafe { read::<u16>(wave + 0x34) } != id {
        return result;
    }
    TARGET_ID.store(id as usize, Ordering::Release);
    let audio = unsafe { read::<usize>(base + 0xa92_4088) };
    let output = unsafe { read::<usize>(base + 0xa92_3120) };
    if audio == 0 || output == 0 {
        return result;
    }
    let buffers = unsafe { read::<usize>(output + 0x28) };
    let channels = unsafe { read::<u16>(wave + 0x78) } as usize;
    if buffers == 0 || !(1..=8).contains(&channels) {
        return result;
    }
    let ptr = MIXER.load(Ordering::Acquire) as *mut SharedMixer;
    let mixer = unsafe { &mut *(*ptr).0.get() };
    let tick = unsafe { read::<u32>(audio + 0x1548) };
    if !mixer.valid || mixer.tick != tick {
        mixer.decoder.render(&mut mixer.block);
        mixer.tick = tick;
        mixer.valid = true;
    }
    for channel in 0..channels {
        let slot = unsafe { read::<u16>(wave + 8 + channel * 2) };
        if slot == u16::MAX {
            continue;
        }
        let out = (buffers + slot as usize * 1024) as *mut f32;
        for (i, frame) in mixer.block.iter().enumerate() {
            let value = if channels == 1 {
                (frame[0] + frame[1]) * 0.5
            } else {
                frame[channel & 1]
            };
            unsafe {
                out.add(i).write(value);
            }
        }
    }
    HITS.fetch_add(1, Ordering::Relaxed);
    result
}

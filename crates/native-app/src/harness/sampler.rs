//! `--profile`: which functions the UI thread spends a step in. A second
//! thread stops it every millisecond, walks its stack and lets it go on;
//! `profile.txt` lists, per step, the share of samples each of our functions
//! was on the stack for. Needs the build's `.pdb` next to the program. The run
//! can hang when the thread is stopped while it holds a lock of the system's
//! loader: start it again.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

/// The UI thread's id; 0 while nothing is sampled.
static THREAD: AtomicU32 = AtomicU32::new(0);
static ON: AtomicBool = AtomicBool::new(false);
static STACKS: Mutex<Vec<Vec<u64>>> = Mutex::new(Vec::new());

#[cfg(windows)]
#[repr(align(16))]
struct Context(windows_sys::Win32::System::Diagnostics::Debug::CONTEXT);

/// Starts sampling the calling thread; [`step`] takes what was found.
#[cfg(windows)]
pub fn start() {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    ON.store(true, Ordering::Relaxed);
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_millis(1));
        if let Some(stack) = sample(THREAD.load(Ordering::Relaxed)) {
            STACKS.lock().unwrap_or_else(|p| p.into_inner()).push(stack);
        }
    });
}

#[cfg(windows)]
fn sample(thread: u32) -> Option<Vec<u64>> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::Debug::{
        GetThreadContext, RtlLookupFunctionEntry, RtlVirtualUnwind, CONTEXT_FULL_AMD64,
        UNW_FLAG_NHANDLER,
    };
    use windows_sys::Win32::System::Threading::{
        OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_SUSPEND_RESUME,
    };
    // Room for the whole stack first: nothing may be allocated while the
    // other thread is stopped, it may hold the allocator's lock.
    let mut stack = Vec::with_capacity(400);
    unsafe {
        let handle = OpenThread(THREAD_GET_CONTEXT | THREAD_SUSPEND_RESUME, 0, thread);
        if handle.is_null() {
            return None;
        }
        let mut context: Context = std::mem::zeroed();
        context.0.ContextFlags = CONTEXT_FULL_AMD64;
        if SuspendThread(handle) != u32::MAX {
            if GetThreadContext(handle, &mut context.0) != 0 {
                while context.0.Rip != 0 && stack.len() < stack.capacity() {
                    stack.push(context.0.Rip);
                    let mut base = 0;
                    let entry =
                        RtlLookupFunctionEntry(context.0.Rip, &mut base, std::ptr::null_mut());
                    if entry.is_null() {
                        // A leaf function: only the return address is there.
                        context.0.Rip = *(context.0.Rsp as *const u64);
                        context.0.Rsp += 8;
                        continue;
                    }
                    let (mut data, mut frame) = (std::ptr::null_mut(), 0);
                    RtlVirtualUnwind(
                        UNW_FLAG_NHANDLER,
                        base,
                        context.0.Rip,
                        entry,
                        &mut context.0,
                        &mut data,
                        &mut frame,
                        std::ptr::null_mut(),
                    );
                }
            }
            ResumeThread(handle);
        }
        CloseHandle(handle);
    }
    Some(stack)
}

#[cfg(windows)]
fn name(address: u64) -> String {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SymFromAddrW, SymInitializeW, SymSetOptions, SYMBOL_INFOW, SYMOPT_DEFERRED_LOADS,
        SYMOPT_UNDNAME,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    static READY: std::sync::Once = std::sync::Once::new();
    const LENGTH: usize = 1024;
    #[repr(C)]
    struct Symbol(SYMBOL_INFOW, [u16; LENGTH]);
    unsafe {
        let process = GetCurrentProcess();
        READY.call_once(|| {
            SymSetOptions(SYMOPT_UNDNAME | SYMOPT_DEFERRED_LOADS);
            let folder: Vec<u16> = std::env::current_exe()
                .ok()
                .and_then(|exe| Some(exe.parent()?.to_string_lossy().into_owned()))
                .unwrap_or_default()
                .encode_utf16()
                .chain(Some(0))
                .collect();
            SymInitializeW(process, folder.as_ptr(), 1);
        });
        let mut symbol: Box<Symbol> = Box::new(std::mem::zeroed());
        symbol.0.SizeOfStruct = std::mem::size_of::<SYMBOL_INFOW>() as u32;
        symbol.0.MaxNameLen = LENGTH as u32;
        let mut offset = 0;
        if SymFromAddrW(process, address, &mut offset, &mut symbol.0) == 0 {
            return String::new();
        }
        let length = (symbol.0.NameLen as usize).min(LENGTH);
        let text = std::slice::from_raw_parts(symbol.0.Name.as_ptr(), length);
        String::from_utf16_lossy(text)
    }
}

#[cfg(not(windows))]
pub fn start() {}

#[cfg(not(windows))]
fn name(_: u64) -> String {
    String::new()
}

/// Drops the samples so far: a step begins.
pub fn clear() {
    STACKS.lock().unwrap_or_else(|p| p.into_inner()).clear();
}

/// Writes the step's functions, most time first, to `profile.txt`.
pub fn step(title: &str, out: &Path) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    let stacks = std::mem::take(&mut *STACKS.lock().unwrap_or_else(|p| p.into_inner()));
    let mut names: HashMap<u64, String> = HashMap::new();
    let (mut within, mut own) = (HashMap::new(), HashMap::new());
    let mut busy = 0usize;
    for stack in &stacks {
        let mut seen: Vec<String> = Vec::new();
        for address in stack {
            let name = names.entry(*address).or_insert_with(|| name(*address));
            if !name.is_empty() && !seen.contains(name) {
                seen.push(name.clone());
            }
        }
        // Waiting for messages is not work.
        if seen.first().is_none_or(|top| {
            [
                "NtUserMsgWait",
                "NtWaitFor",
                "NtUserGetMessage",
                "NtUserPeek",
            ]
            .iter()
            .any(|wait| top.contains(wait))
        }) {
            continue;
        }
        busy += 1;
        *own.entry(seen[0].clone()).or_insert(0usize) += 1;
        for name in seen {
            *within.entry(name).or_insert(0usize) += 1;
        }
    }
    let mut text = format!("\n=== {title}: {busy} busy of {} samples\n", stacks.len());
    let mut list = |label: &str, counts: HashMap<String, usize>, ours: bool, most: usize| {
        let mut counts: Vec<_> = counts
            .into_iter()
            .filter(|(name, _)| !ours || name.contains("vrcx_0"))
            .collect();
        counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        text.push_str(&format!("-- {label}\n"));
        for (name, count) in counts.into_iter().take(most) {
            let share = count as f64 * 100. / busy.max(1) as f64;
            let name: String = name.chars().take(220).collect();
            text.push_str(&format!("{share:5.1}%  {name}\n"));
        }
    };
    list("ours, with what they call", within, true, 45);
    list("where it was", own, false, 25);
    use std::io::Write as _;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out.join("profile.txt"))
    {
        let _ = file.write_all(text.as_bytes());
    }
}

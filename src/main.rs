#[cfg(target_os = "linux")]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

// Package reads use several worker threads and leave many short-lived allocations behind.
// Keep their arenas shared and return unused pages even while the window is idle.
#[cfg(target_os = "linux")]
#[unsafe(export_name = "_rjem_malloc_conf")]
static JEMALLOC_CONF: &u8 =
    &c"narenas:1,tcache_max:4096,background_thread:true,dirty_decay_ms:100,muzzy_decay_ms:0,thp:never"
        .to_bytes_with_nul()[0];

fn main() {
    #[cfg(target_os = "linux")]
    // Use ordinary pages for scattered allocations in the native libraries, too.
    // This setting applies only to this process and its children.
    unsafe {
        libc::prctl(libc::PR_SET_THP_DISABLE, 1_usize, 0_usize, 0_usize, 0_usize);
    }
    splat::run();
}

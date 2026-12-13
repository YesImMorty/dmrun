#[cfg(all(target_os = "linux", feature = "jemalloc"))]
mod allocator;

fn main() -> anyhow::Result<()> {
    dmrun::cli_main()
}

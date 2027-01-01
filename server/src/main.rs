#[cfg(any(
    all(target_os = "linux", feature = "jemalloc"),
    all(target_os = "windows", feature = "mimalloc"),
))]
mod allocator;

fn main() -> anyhow::Result<()> {
    dmrun::cli_main()
}

pub mod core;
pub mod license;
pub mod modules;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Current FileWorks core version.
pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_consistent() {
        assert_eq!(super::VERSION, include_str!("../VERSION").trim());
    }
}

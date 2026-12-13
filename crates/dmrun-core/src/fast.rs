//! Hash maps with a fast, non-cryptographic hasher. The runtime looks up var
//! and proc names constantly; std's SipHash showed up as ~9% of tg's boot.

pub type HashMap<K, V> = std::collections::HashMap<K, V, foldhash::fast::RandomState>;
pub type HashSet<K> = std::collections::HashSet<K, foldhash::fast::RandomState>;

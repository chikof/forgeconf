//! [`ToNode`]: the inverse of [`FromNode`](crate::FromNode).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt::{self, Display, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::num::{
    NonZeroI8,
    NonZeroI16,
    NonZeroI32,
    NonZeroI64,
    NonZeroI128,
    NonZeroIsize,
    NonZeroU8,
    NonZeroU16,
    NonZeroU32,
    NonZeroU64,
    NonZeroU128,
    NonZeroUsize,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::{ConfigNode, Text};

/// Trait implemented by types that can be turned back into a [`ConfigNode`].
///
/// The inverse of [`FromNode`](crate::FromNode): `#[derive(ToNode)]` reads the
/// same `#[config(...)]` attributes as `#[derive(Config)]`, so the keys it
/// writes are the keys the loader reads. A [`PathBuf`] is written with
/// [`to_string_lossy`](std::path::Path::to_string_lossy), so a path that is
/// not valid UTF-8 comes back with replacement characters. A [`HashSet`]
/// becomes an array in the set's iteration order, which is unspecified.
pub trait ToNode {
    /// The value as a configuration tree. Loading it back through
    /// [`FromNode::from_node`](crate::FromNode::from_node) gives an equal
    /// value.
    #[must_use]
    fn to_node(&self) -> ConfigNode;
}

/// Room for the longest integer and most address texts; longer text falls
/// back to a [`String`].
const BUF_LEN: usize = 48;

/// Stack buffer a short [`Display`] value is formatted into, so text that fits
/// in a [`Text`] never touches the allocator.
struct Buf {
    bytes: [u8; BUF_LEN],
    len: usize,
}

impl Write for Buf {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.len.checked_add(s.len()).ok_or(fmt::Error)?;
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn text_of(value: &dyn Display) -> Text {
    let mut buf = Buf { bytes: [0; BUF_LEN], len: 0 };
    if write!(buf, "{value}").is_ok() {
        let written = buf
            .bytes
            .get(..buf.len)
            .and_then(|bytes| std::str::from_utf8(bytes).ok());
        if let Some(text) = written {
            return Text::from(text);
        }
    }
    Text::from(value.to_string())
}

/// Text a source writes without quotes: numbers.
fn display(value: &dyn Display) -> ConfigNode {
    ConfigNode::bare_scalar(text_of(value))
}

/// Text a source quotes: addresses and durations.
fn display_str(value: &dyn Display) -> ConfigNode {
    ConfigNode::str_scalar(text_of(value))
}

macro_rules! impl_display {
    ($how:ident; $($ty:ty),* $(,)?) => {
        $(
            impl ToNode for $ty {
                fn to_node(&self) -> ConfigNode {
                    $how(self)
                }
            }
        )*
    };
}

impl_display!(display; i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize);
impl_display!(
    display;
    NonZeroU8,
    NonZeroU16,
    NonZeroU32,
    NonZeroU64,
    NonZeroU128,
    NonZeroUsize,
    NonZeroI8,
    NonZeroI16,
    NonZeroI32,
    NonZeroI64,
    NonZeroI128,
    NonZeroIsize,
);
impl_display!(display_str; IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6);

// `Display` for floats is the shortest text that parses back to the same
// value. NaN prints with a capital, which the number grammar rejects, so it is
// spelled the way `str::parse` and the TOML number rules expect.
macro_rules! impl_float {
    ($($ty:ty),*) => {
        $(
            impl ToNode for $ty {
                fn to_node(&self) -> ConfigNode {
                    if self.is_nan() { ConfigNode::bare_scalar("nan") } else { display(self) }
                }
            }
        )*
    };
}

impl_float!(f32, f64);

impl ToNode for ConfigNode {
    fn to_node(&self) -> ConfigNode {
        self.clone()
    }
}

impl ToNode for str {
    fn to_node(&self) -> ConfigNode {
        ConfigNode::str_scalar(self)
    }
}

impl ToNode for String {
    fn to_node(&self) -> ConfigNode {
        ConfigNode::str_scalar(self.as_str())
    }
}

impl ToNode for bool {
    fn to_node(&self) -> ConfigNode {
        ConfigNode::bare_scalar(if *self { "true" } else { "false" })
    }
}

impl ToNode for char {
    fn to_node(&self) -> ConfigNode {
        let mut buf = [0; 4];
        ConfigNode::str_scalar(&*self.encode_utf8(&mut buf))
    }
}

impl ToNode for PathBuf {
    fn to_node(&self) -> ConfigNode {
        ConfigNode::str_scalar(&*self.to_string_lossy())
    }
}

// The unit is the coarsest one that keeps the value exact, and every count
// stays within what `parse_duration` reads: it sums in u128, which holds
// `u64::MAX` seconds in nanoseconds with room to spare.
impl ToNode for Duration {
    fn to_node(&self) -> ConfigNode {
        if self.subsec_nanos() == 0 {
            return display_str(&format_args!("{}s", self.as_secs()));
        }
        let nanos = self.as_nanos();
        if nanos % 1_000_000 == 0 {
            display_str(&format_args!("{}ms", nanos / 1_000_000))
        } else if nanos % 1_000 == 0 {
            display_str(&format_args!("{}us", nanos / 1_000))
        } else {
            display_str(&format_args!("{nanos}ns"))
        }
    }
}

impl<T: ToNode> ToNode for Option<T> {
    fn to_node(&self) -> ConfigNode {
        match self {
            Some(value) => value.to_node(),
            None => ConfigNode::null(),
        }
    }
}

fn array_of<'a, T: ToNode + 'a>(items: impl Iterator<Item = &'a T>) -> ConfigNode {
    ConfigNode::array(items.map(ToNode::to_node).collect())
}

impl<T: ToNode> ToNode for Vec<T> {
    fn to_node(&self) -> ConfigNode {
        array_of(self.iter())
    }
}

impl<T: ToNode> ToNode for VecDeque<T> {
    fn to_node(&self) -> ConfigNode {
        array_of(self.iter())
    }
}

impl<T: ToNode, S> ToNode for HashSet<T, S> {
    fn to_node(&self) -> ConfigNode {
        array_of(self.iter())
    }
}

impl<T: ToNode> ToNode for BTreeSet<T> {
    fn to_node(&self) -> ConfigNode {
        array_of(self.iter())
    }
}

impl<T: ToNode, const N: usize> ToNode for [T; N] {
    fn to_node(&self) -> ConfigNode {
        array_of(self.iter())
    }
}

fn table_of<'a, K: Display + 'a, V: ToNode + 'a>(
    entries: impl Iterator<Item = (&'a K, &'a V)>,
) -> ConfigNode {
    ConfigNode::table(
        entries
            .map(|(key, value)| (text_of(key), value.to_node()))
            .collect(),
    )
}

impl<K: Display, V: ToNode, S> ToNode for HashMap<K, V, S> {
    fn to_node(&self) -> ConfigNode {
        table_of(self.iter())
    }
}

impl<K: Display, V: ToNode> ToNode for BTreeMap<K, V> {
    fn to_node(&self) -> ConfigNode {
        table_of(self.iter())
    }
}

impl<T: ToNode + ?Sized> ToNode for Box<T> {
    fn to_node(&self) -> ConfigNode {
        (**self).to_node()
    }
}

impl<T: ToNode + ?Sized> ToNode for Arc<T> {
    fn to_node(&self) -> ConfigNode {
        (**self).to_node()
    }
}

impl<T: ToNode + ?Sized> ToNode for &T {
    fn to_node(&self) -> ConfigNode {
        (**self).to_node()
    }
}

#[cfg(test)]
mod test {
    #![allow(clippy::unwrap_used, reason = "tests assert on known-good fixtures")]

    use super::*;
    use crate::{FromNode, Value};

    fn text(node: &ConfigNode) -> &str {
        node.as_str().unwrap()
    }

    #[test]
    fn scalars_are_text() {
        assert_eq!(text(&8080_u16.to_node()), "8080");
        assert_eq!(text(&(-7_i64).to_node()), "-7");
        assert_eq!(text(&u128::MAX.to_node()), u128::MAX.to_string());
        assert_eq!(text(&true.to_node()), "true");
        assert_eq!(text(&'é'.to_node()), "é");
        assert_eq!(text(&"a b".to_node()), "a b");
        assert_eq!(text(&1.5_f64.to_node()), "1.5");
        assert_eq!(text(&IpAddr::from([127, 0, 0, 1]).to_node()), "127.0.0.1");
        assert_eq!(text(&Ipv6Addr::LOCALHOST.to_node()), "::1");
    }

    #[test]
    fn long_text_falls_back_to_a_string() {
        let addr: SocketAddrV6 = "[ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff%4294967295]:65535"
            .parse()
            .unwrap();
        assert_eq!(text(&addr.to_node()), addr.to_string());
    }

    #[test]
    fn floats_read_back() {
        for value in [0.1, -2.5e-300, f64::MAX, f64::MIN_POSITIVE, f64::INFINITY, f64::NEG_INFINITY]
        {
            assert_eq!(f64::from_node(&value.to_node()).unwrap(), value);
        }
        assert_eq!(text(&f64::NAN.to_node()), "nan");
        assert!(f64::from_node(&f64::NAN.to_node()).unwrap().is_nan());
        assert_eq!(f32::from_node(&0.1_f32.to_node()).unwrap(), 0.1_f32);
    }

    #[test]
    fn durations_use_the_coarsest_exact_unit() {
        let cases = [
            (Duration::ZERO, "0s"),
            (Duration::from_secs(90), "90s"),
            (Duration::from_millis(1500), "1500ms"),
            (Duration::from_micros(1_000_001), "1000001us"),
            (Duration::new(1, 1), "1000000001ns"),
        ];
        for (duration, expected) in cases {
            let node = duration.to_node();
            assert_eq!(text(&node), expected);
            assert_eq!(Duration::from_node(&node).unwrap(), duration);
        }
        let longest = Duration::new(u64::MAX, 999_999_999);
        assert_eq!(Duration::from_node(&longest.to_node()).unwrap(), longest);
    }

    #[test]
    fn option_none_is_null() {
        assert!(None::<u8>.to_node().is_null());
        assert_eq!(text(&Some(3_u8).to_node()), "3");
    }

    #[test]
    fn collections_are_arrays_and_tables() {
        let list = vec![1_u8, 2].to_node();
        assert_eq!(list.as_array().map(<[_]>::len), Some(2));
        assert_eq!(<[u8; 2]>::from_node(&[7_u8, 8].to_node()).unwrap(), [7, 8]);
        let map = BTreeMap::from([(2_u8, "b"), (1, "a")]).to_node();
        let Value::Table(table) = map.value() else { panic!("table") };
        assert_eq!(table.keys().map(Text::as_str).collect::<Vec<_>>(), ["1", "2"]);
        assert_eq!(map.get("2").and_then(ConfigNode::as_str), Some("b"));
    }

    #[test]
    fn pointers_delegate() {
        assert_eq!(text(&Box::new(4_u8).to_node()), "4");
        assert_eq!(text(&Arc::<str>::from("x").to_node()), "x");
        assert_eq!(text(&Box::<str>::from("y").to_node()), "y");
        fn through<T: ToNode>(value: T) -> ConfigNode {
            value.to_node()
        }
        let five = &5_u8;
        assert_eq!(text(&through(five)), "5");
    }

    #[test]
    fn path_is_lossy_text() {
        assert_eq!(text(&PathBuf::from("/etc/app.toml").to_node()), "/etc/app.toml");
    }

    #[test]
    fn config_node_clones() {
        let node = ConfigNode::scalar("a");
        assert_eq!(node.to_node(), node);
    }
}

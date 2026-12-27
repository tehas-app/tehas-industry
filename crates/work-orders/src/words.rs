//! An enum whose values are words in the store: each word stands in one
//! place, for writing and for reading.

macro_rules! words {
    (
        $(#[$doc:meta])*
        $name:ident, $what:literal,
        $($(#[$each:meta])* $value:ident = $word:literal),+ $(,)?
    ) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$each])* $value),+
        }

        impl $name {
            /// Its word, as the store keeps it.
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$value => $word),+
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl std::str::FromStr for $name {
            type Err = tehas_ports::NotValid;

            fn from_str(word: &str) -> Result<Self, Self::Err> {
                match word {
                    $($word => Ok(Self::$value),)+
                    _ => Err(tehas_ports::NotValid { what: $what }),
                }
            }
        }
    };
}
pub(crate) use words;

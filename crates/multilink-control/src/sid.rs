use std::fmt;

/// The Windows account of one person, not of a group known to everyone. Names
/// can be changed and given to somebody else, this number cannot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sid(String);

impl Sid {
    /// Local and domain accounts (`S-1-5-21-…`) and Entra ID (`S-1-12-1-…`).
    /// The caller still has to ask Windows whether it is a user.
    pub fn parse(text: &str) -> Option<Self> {
        let numbers = text
            .strip_prefix("S-1-5-21-")
            .or_else(|| text.strip_prefix("S-1-12-1-"))?;
        let valid = |number: &str| {
            number
                .parse::<u32>()
                .is_ok_and(|parsed| parsed.to_string() == number)
        };
        (numbers.split('-').count() == 4 && numbers.split('-').all(valid))
            .then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Sid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_account_of_one_person_is_accepted() {
        for good in ["S-1-5-21-1-2-3-1001", "S-1-12-1-4294967295-2-3-4"] {
            assert_eq!(Sid::parse(good).unwrap().as_str(), good);
        }
        for bad in [
            "",
            // Everyone, all signed-in users, administrators.
            "S-1-1-0",
            "S-1-5-11",
            "S-1-5-32-544",
            "S-1-5-21-1-2-3",
            "S-1-5-21-1-2-3-4-5",
            "S-1-5-21-1-2-3-4294967296",
            "S-1-5-21-1-2-3-01",
            "S-1-5-21-1-2-3-+1",
            " S-1-5-21-1-2-3-1001",
            // Would add a rule for everyone to the access list.
            "S-1-5-21-1-2-3-1001)(A;;GA;;;WD",
        ] {
            assert_eq!(Sid::parse(bad), None, "{bad}");
        }
    }
}

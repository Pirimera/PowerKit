//! SemVer precedence for the JavaScript registry. Other managers can use
//! non-SemVer releases and keep their own comparison rules.

/// The order of the variants follows SemVer. Comparing digit count first
/// makes numeric comparison exact even for identifiers larger than u64.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Identifier<'a> {
    Number(usize, &'a str),
    Text(&'a str),
}

fn identifier(value: &str) -> Identifier<'_> {
    if value.bytes().all(|byte| byte.is_ascii_digit()) {
        Identifier::Number(value.len(), value)
    } else {
        Identifier::Text(value)
    }
}

fn valid_parts(value: &str, prerelease: bool) -> bool {
    value.split('.').all(|part| {
        !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !(prerelease
                && part.len() > 1
                && part.starts_with('0')
                && matches!(identifier(part), Identifier::Number(..)))
    })
}

struct Version<'a> {
    release: [(usize, &'a str); 3],
    prerelease: Option<&'a str>,
}

fn parse(value: &str) -> Option<Version<'_>> {
    let value = match value.split_once('+') {
        Some((version, build)) if valid_parts(build, false) => version,
        Some(_) => return None,
        None => value,
    };
    let (release, prerelease) = match value.split_once('-') {
        Some((release, pre)) if valid_parts(pre, true) => (release, Some(pre)),
        Some(_) => return None,
        None => (value, None),
    };
    let mut parts = release.split('.');
    let mut number = || {
        let part = parts.next()?;
        match identifier(part) {
            Identifier::Number(len, digits)
                if len == 1 || (len > 1 && !digits.starts_with('0')) =>
            {
                Some((len, digits))
            }
            _ => None,
        }
    };
    let release = [number()?, number()?, number()?];
    parts.next().is_none().then_some(Version {
        release,
        prerelease,
    })
}

/// Invalid versions leave the package unchecked. A stable release outranks
/// all prereleases of the same version, regardless of build metadata.
pub fn js_update_available(available: &str, installed: &str) -> Option<bool> {
    let new = parse(available)?;
    let old = parse(installed)?;
    if new.release != old.release {
        return Some(new.release > old.release);
    }
    Some(match (new.prerelease, old.prerelease) {
        (None, Some(_)) => true,
        (Some(a), Some(b)) => a
            .split('.')
            .map(identifier)
            .cmp(b.split('.').map(identifier))
            .is_gt(),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::js_update_available;

    #[test]
    fn semver_precedence_handles_stable_prerelease_and_numeric_identifiers() {
        let releases = [
            "1.0.0-1",
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1-rc.1",
            "1.2.9",
            "1.10.0",
            "2.0.0",
            "999999999999999999999.0.0",
            "1000000000000000000000.0.0",
        ];
        for [old, new] in releases.array_windows() {
            assert_eq!(js_update_available(new, old), Some(true), "{new} > {old}");
            assert_eq!(js_update_available(old, new), Some(false), "{old} < {new}");
        }
    }

    #[test]
    fn build_metadata_does_not_affect_precedence() {
        for version in ["1.2.3", "1.2.3-rc.1", "1.2.3-01alpha"] {
            let build = format!("{version}+001.build-9");
            assert_eq!(js_update_available(&build, version), Some(false));
            assert_eq!(js_update_available(version, &build), Some(false));
        }
    }

    #[test]
    fn invalid_semver_is_inconclusive_in_either_position() {
        for bad in [
            "",
            "dev",
            "1.0",
            "01.0.0",
            "1.0.00",
            "1..0",
            "1.0.0.1",
            "1.0.0-",
            "1.0.0-rc.01",
            "1.0.0-rc..1",
            "1.0.0+build+extra",
            "1.0.0+b.",
            "1.0.0+",
            "1.0.0-α",
            "1.0.0-v_1",
            "1.0.0 ",
        ] {
            assert_eq!(js_update_available(bad, "1.2.3"), None, "{bad}");
            assert_eq!(js_update_available("1.2.3", bad), None, "{bad}");
        }
    }
}

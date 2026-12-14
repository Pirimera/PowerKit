//! Time since the last successful package check, rounded to complete units.
use crate::{locale::UiLanguage, primitives::UtcTicks};

/// Equality of these values means there is no need to refresh the label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckAge {
    JustNow,
    Minutes(u64),
    Hours(u64),
    Days(u64),
}

impl CheckAge {
    /// A future stamp after a clock change is better shown as an absolute time.
    pub fn between(checked: UtcTicks, now: UtcTicks) -> Option<Self> {
        let elapsed = u64::try_from(now.unix_ms().checked_sub(checked.unix_ms())?).ok()?;
        let minutes = elapsed / 60_000;
        Some(match minutes {
            0 => Self::JustNow,
            1..60 => Self::Minutes(minutes),
            60..1_440 => Self::Hours(minutes / 60),
            _ => Self::Days(minutes / 1_440),
        })
    }

    pub fn label(self, language: UiLanguage) -> String {
        use UiLanguage::{Arabic, English, Turkish};
        let (count, tr, en, ar, dual, plural) = match self {
            Self::JustNow => {
                return match language {
                    Turkish => "az önce",
                    English => "just now",
                    Arabic => "الآن",
                }
                .into();
            }
            Self::Minutes(n) => (n, "dakika", "minute", "دقيقة", "دقيقتين", "دقائق"),
            Self::Hours(n) => (n, "saat", "hour", "ساعة", "ساعتين", "ساعات"),
            Self::Days(n) => (n, "gün", "day", "يوم", "يومين", "أيام"),
        };
        match language {
            Turkish => format!("{count} {tr} önce"),
            English if count == 1 => format!("1 {en} ago"),
            English => format!("{count} {en}s ago"),
            Arabic => match count {
                1 => format!("منذ {ar}"),
                2 => format!("منذ {dual}"),
                n if (3..=10).contains(&(n % 100)) => format!("منذ {n} {plural}"),
                n if n % 100 >= 11 && matches!(self, Self::Days(_)) => format!("منذ {n} يومًا"),
                n => format!("منذ {n} {ar}"),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use UiLanguage::{Arabic, English, Turkish};

    #[test]
    fn age_changes_only_at_completed_unit_boundaries() {
        let checked = UtcTicks::from_unix_ms(1_790_000_031_700);
        let age = |ms| CheckAge::between(checked, checked.plus_ms(ms)).unwrap();
        assert_eq!(age(0), CheckAge::JustNow);
        assert_eq!(age(59_999), CheckAge::JustNow);
        assert_eq!(age(60_000), CheckAge::Minutes(1));
        assert_eq!(age(3_599_999), CheckAge::Minutes(59));
        assert_eq!(age(3_600_000), CheckAge::Hours(1));
        assert_eq!(age(86_399_999), CheckAge::Hours(23));
        assert_eq!(age(86_400_000), CheckAge::Days(1));
        assert_eq!(CheckAge::between(checked.plus_ms(60_000), checked), None);
    }

    #[test]
    fn age_phrases_use_local_grammar() {
        assert_eq!(CheckAge::JustNow.label(Turkish), "az önce");
        assert_eq!(CheckAge::Minutes(5).label(Turkish), "5 dakika önce");
        assert_eq!(CheckAge::Hours(1).label(English), "1 hour ago");
        assert_eq!(CheckAge::Days(3).label(English), "3 days ago");
        assert_eq!(CheckAge::Minutes(1).label(Arabic), "منذ دقيقة");
        assert_eq!(CheckAge::Hours(2).label(Arabic), "منذ ساعتين");
        assert_eq!(CheckAge::Days(4).label(Arabic), "منذ 4 أيام");
        assert_eq!(CheckAge::Days(11).label(Arabic), "منذ 11 يومًا");
    }
}

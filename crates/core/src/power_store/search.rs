//! Shared matching for local text fields. Transformed strings never become
//! package keys, sort keys or arguments passed to a remote catalogue.

/// A trimmed query prepared once for the whole list.
pub struct PackageTextQuery(String);

impl PackageTextQuery {
    pub fn new(query: &str) -> Self {
        Self(search_text(query.trim()))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn matches(&self, field: &str) -> bool {
        if self.is_empty() {
            return true;
        }
        if field.is_ascii() {
            return field
                .as_bytes()
                .windows(self.0.len())
                .any(|part| part.eq_ignore_ascii_case(self.0.as_bytes()));
        }
        search_text(field).contains(&self.0)
    }
}

fn search_text(text: &str) -> String {
    // Technical identifiers and translated names occur together, regardless
    // of the UI locale. Match both Turkish I pairs and English ASCII casing.
    let mut result = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            'İ' | 'ı' => result.push('i'),
            '\u{0307}' if result.ends_with('i') => {} // decomposed dotted I
            // Arabic names are often typed without elongation or vowel marks.
            '\u{0640}' | '\u{064b}'..='\u{0652}' | '\u{0670}' => {}
            '٠'..='٩' => result.push((b'0' + (ch as u32 - '٠' as u32) as u8) as char),
            _ => result.extend(ch.to_lowercase()),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_name_search_handles_turkish_english_and_arabic_without_losing_punctuation() {
        for (field, input) in [
            ("İzmir", "izmir"),
            ("I\u{0307}zmir", "izmir"),
            ("IŞIK", "ışık"),
            ("ışık", "IŞIK"),
            ("Git.Git", " git.GIT "),
            ("حُزْمَة Git-2.0", "حزمة git-٢.٠"),
            ("العـربية", "العربية"),
        ] {
            assert!(
                PackageTextQuery::new(input).matches(field),
                "{field} / {input}"
            );
        }
        assert!(!PackageTextQuery::new("Git-Git").matches("Git.Git"));
        assert!(!PackageTextQuery::new("İzmir").matches("İstanbul"));
        assert!(PackageTextQuery::new("  ").matches(""));
    }
}

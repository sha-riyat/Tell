//! Complete catalog of all 38 INT4 `.tzf.gz` packs (covering 75 languages & scripts)
//! published in `TelegramMessenger/TinyASR` on Hugging Face.

pub const HF_MODELS_BASE_URL: &str =
    "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models";

pub const SILERO_VAD_GZ: &str = "silero_vad.onnx.gz";
pub const SILERO_VAD_FILE: &str = "silero_vad.onnx";

pub const TINYPAR_GZ: &str = "tinypar.tpar.gz";
pub const TINYPAR_FILE: &str = "tinypar.tpar";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageEntry {
    /// Exact language code passed to `tinyasr::Session::new` (e.g. `"fr"`, `"en"`).
    pub code: &'static str,
    /// Uppercase short badge rendered on the TX-48 telemetry row (e.g. `"FR"`, `"EN"`).
    pub badge: &'static str,
    /// Human-readable display label for the System Tray menu.
    pub display_name: &'static str,
    /// Pack stem in `TelegramMessenger/TinyASR/models/<pack_id>.tzf.gz`.
    pub pack_id: &'static str,
    /// Approximate compressed download size in MB.
    pub approx_mb: u16,
}

impl LanguageEntry {
    pub fn remote_gz_filename(&self) -> String {
        format!("{}.tzf.gz", self.pack_id)
    }

    pub fn local_tzf_filename(&self) -> String {
        format!("{}.tzf", self.pack_id)
    }
}

/// All 75 supported languages/scripts mapped to their official `TelegramMessenger/TinyASR` INT4 packs.
pub static LANGUAGES: &[LanguageEntry] = &[
    // Priority Western & Major Global Languages
    LanguageEntry {
        code: "fr",
        badge: "FR",
        display_name: "Français (French)",
        pack_id: "fr-de",
        approx_mb: 32,
    },
    LanguageEntry {
        code: "en",
        badge: "EN",
        display_name: "English",
        pack_id: "en-es-it-pt",
        approx_mb: 32,
    },
    LanguageEntry {
        code: "es",
        badge: "ES",
        display_name: "Español (Spanish)",
        pack_id: "en-es-it-pt",
        approx_mb: 32,
    },
    LanguageEntry {
        code: "de",
        badge: "DE",
        display_name: "Deutsch (German)",
        pack_id: "fr-de",
        approx_mb: 32,
    },
    LanguageEntry {
        code: "it",
        badge: "IT",
        display_name: "Italiano (Italian)",
        pack_id: "en-es-it-pt",
        approx_mb: 32,
    },
    LanguageEntry {
        code: "pt",
        badge: "PT",
        display_name: "Português (Portuguese)",
        pack_id: "en-es-it-pt",
        approx_mb: 32,
    },
    LanguageEntry {
        code: "ar",
        badge: "AR",
        display_name: "العربية (Arabic)",
        pack_id: "ar",
        approx_mb: 31,
    },
    LanguageEntry {
        code: "ru",
        badge: "RU",
        display_name: "Русский (Russian)",
        pack_id: "en-ru-uk",
        approx_mb: 33,
    },
    LanguageEntry {
        code: "uk",
        badge: "UK",
        display_name: "Українська (Ukrainian)",
        pack_id: "en-ru-uk",
        approx_mb: 33,
    },
    LanguageEntry {
        code: "zh",
        badge: "ZH",
        display_name: "中文 (Chinese Mandarin)",
        pack_id: "zh",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "yue",
        badge: "YUE",
        display_name: "粵語 (Cantonese)",
        pack_id: "yue",
        approx_mb: 40,
    },
    LanguageEntry {
        code: "ja",
        badge: "JA",
        display_name: "日本語 (Japanese)",
        pack_id: "ja",
        approx_mb: 39,
    },
    LanguageEntry {
        code: "ko",
        badge: "KO",
        display_name: "한국어 (Korean)",
        pack_id: "ko",
        approx_mb: 38,
    },
    // Northern, Central & Eastern Europe
    LanguageEntry {
        code: "nl",
        badge: "NL",
        display_name: "Nederlands (Dutch)",
        pack_id: "nl-sv-no-da-is-af",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "sv",
        badge: "SV",
        display_name: "Svenska (Swedish)",
        pack_id: "nl-sv-no-da-is-af",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "no",
        badge: "NO",
        display_name: "Norsk (Norwegian)",
        pack_id: "nl-sv-no-da-is-af",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "da",
        badge: "DA",
        display_name: "Dansk (Danish)",
        pack_id: "nl-sv-no-da-is-af",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "is",
        badge: "IS",
        display_name: "Íslenska (Icelandic)",
        pack_id: "nl-sv-no-da-is-af",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "af",
        badge: "AF",
        display_name: "Afrikaans",
        pack_id: "nl-sv-no-da-is-af",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "pl",
        badge: "PL",
        display_name: "Polski (Polish)",
        pack_id: "pl-cs-sk",
        approx_mb: 32,
    },
    LanguageEntry {
        code: "cs",
        badge: "CS",
        display_name: "Čeština (Czech)",
        pack_id: "pl-cs-sk",
        approx_mb: 32,
    },
    LanguageEntry {
        code: "sk",
        badge: "SK",
        display_name: "Slovenčina (Slovak)",
        pack_id: "pl-cs-sk",
        approx_mb: 32,
    },
    LanguageEntry {
        code: "hu",
        badge: "HU",
        display_name: "Magyar (Hungarian)",
        pack_id: "hu-fi-et",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "fi",
        badge: "FI",
        display_name: "Suomi (Finnish)",
        pack_id: "hu-fi-et",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "et",
        badge: "ET",
        display_name: "Eesti (Estonian)",
        pack_id: "hu-fi-et",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "lt",
        badge: "LT",
        display_name: "Lietuvių (Lithuanian)",
        pack_id: "lt-lv",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "lv",
        badge: "LV",
        display_name: "Latviešu (Latvian)",
        pack_id: "lt-lv",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "ro",
        badge: "RO",
        display_name: "Română (Romanian)",
        pack_id: "ro-sq",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "sq",
        badge: "SQ",
        display_name: "Shqip (Albanian)",
        pack_id: "ro-sq",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "el",
        badge: "EL",
        display_name: "Ελληνικά (Greek)",
        pack_id: "el",
        approx_mb: 36,
    },
    LanguageEntry {
        code: "be",
        badge: "BE",
        display_name: "Беларуская (Belarusian)",
        pack_id: "be",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "bg",
        badge: "BG",
        display_name: "Български (Bulgarian)",
        pack_id: "bg-sr-hr-bs-sl-mk",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "sr",
        badge: "SR",
        display_name: "Српски / Srpski (Serbian)",
        pack_id: "bg-sr-hr-bs-sl-mk",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "hr",
        badge: "HR",
        display_name: "Hrvatski (Croatian)",
        pack_id: "bg-sr-hr-bs-sl-mk",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "bs",
        badge: "BS",
        display_name: "Bosanski (Bosnian)",
        pack_id: "bg-sr-hr-bs-sl-mk",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "sl",
        badge: "SL",
        display_name: "Slovenščina (Slovenian)",
        pack_id: "bg-sr-hr-bs-sl-mk",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "mk",
        badge: "MK",
        display_name: "Македонски (Macedonian)",
        pack_id: "bg-sr-hr-bs-sl-mk",
        approx_mb: 37,
    },
    // Middle East, Caucasus & Central Asia
    LanguageEntry {
        code: "tr",
        badge: "TR",
        display_name: "Türkçe (Turkish)",
        pack_id: "tr-az",
        approx_mb: 31,
    },
    LanguageEntry {
        code: "az",
        badge: "AZ",
        display_name: "Azərbaycan (Azerbaijani)",
        pack_id: "tr-az",
        approx_mb: 31,
    },
    LanguageEntry {
        code: "he",
        badge: "HE",
        display_name: "עברית (Hebrew)",
        pack_id: "he",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "fa",
        badge: "FA",
        display_name: "فارسی (Persian)",
        pack_id: "fa",
        approx_mb: 36,
    },
    LanguageEntry {
        code: "ku-Kurmanji",
        badge: "KU",
        display_name: "Kurdî Kurmancî (Kurdish)",
        pack_id: "ku",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "ku-Sorani",
        badge: "CKB",
        display_name: "کوردیی سۆرانی (Sorani)",
        pack_id: "ku",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "ka",
        badge: "KA",
        display_name: "ქართული (Georgian)",
        pack_id: "ka-hy",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "hy",
        badge: "HY",
        display_name: "Հայերեն (Armenian)",
        pack_id: "ka-hy",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "kk",
        badge: "KK",
        display_name: "Қазақша (Kazakh)",
        pack_id: "kk-ky",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "ky",
        badge: "KY",
        display_name: "Кыргызча (Kyrgyz)",
        pack_id: "kk-ky",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "uz",
        badge: "UZ",
        display_name: "Oʻzbekcha (Uzbek)",
        pack_id: "uz",
        approx_mb: 34,
    },
    LanguageEntry {
        code: "tg",
        badge: "TG",
        display_name: "Тоҷикӣ (Tajik)",
        pack_id: "tg",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "tk",
        badge: "TK",
        display_name: "Türkmençe (Turkmen)",
        pack_id: "tk",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "tt",
        badge: "TT",
        display_name: "Татарча (Tatar)",
        pack_id: "tt-ba",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "ba",
        badge: "BA",
        display_name: "Башҡортса (Bashkir)",
        pack_id: "tt-ba",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "mn",
        badge: "MN",
        display_name: "Монгол (Mongolian)",
        pack_id: "mn",
        approx_mb: 37,
    },
    // South & Southeast Asia + Africa
    LanguageEntry {
        code: "hi",
        badge: "HI",
        display_name: "हिन्दी (Hindi)",
        pack_id: "hi-mr-ur",
        approx_mb: 32,
    },
    LanguageEntry {
        code: "mr",
        badge: "MR",
        display_name: "मराठी (Marathi)",
        pack_id: "hi-mr-ur",
        approx_mb: 32,
    },
    LanguageEntry {
        code: "ur",
        badge: "UR",
        display_name: "اردو (Urdu)",
        pack_id: "hi-mr-ur",
        approx_mb: 32,
    },
    LanguageEntry {
        code: "bn",
        badge: "BN",
        display_name: "বাংলা (Bengali)",
        pack_id: "bn",
        approx_mb: 36,
    },
    LanguageEntry {
        code: "gu",
        badge: "GU",
        display_name: "ગુજરાતી (Gujarati)",
        pack_id: "gu-bn-pa-si-or-as",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "pa",
        badge: "PA",
        display_name: "ਪੰਜਾਬੀ (Punjabi)",
        pack_id: "gu-bn-pa-si-or-as",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "si",
        badge: "SI",
        display_name: "සිංහල (Sinhala)",
        pack_id: "gu-bn-pa-si-or-as",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "or",
        badge: "OR",
        display_name: "ଓଡ଼ିଆ (Odia)",
        pack_id: "gu-bn-pa-si-or-as",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "as",
        badge: "AS",
        display_name: "অসমীয়া (Assamese)",
        pack_id: "gu-bn-pa-si-or-as",
        approx_mb: 38,
    },
    LanguageEntry {
        code: "ta",
        badge: "TA",
        display_name: "தமிழ் (Tamil)",
        pack_id: "ta-te-kn-ml",
        approx_mb: 39,
    },
    LanguageEntry {
        code: "te",
        badge: "TE",
        display_name: "తెలుగు (Telugu)",
        pack_id: "ta-te-kn-ml",
        approx_mb: 39,
    },
    LanguageEntry {
        code: "kn",
        badge: "KN",
        display_name: "ಕನ್ನಡ (Kannada)",
        pack_id: "ta-te-kn-ml",
        approx_mb: 39,
    },
    LanguageEntry {
        code: "ml",
        badge: "ML",
        display_name: "മലയാളം (Malayalam)",
        pack_id: "ta-te-kn-ml",
        approx_mb: 39,
    },
    LanguageEntry {
        code: "id",
        badge: "ID",
        display_name: "Bahasa Indonesia",
        pack_id: "id-ms",
        approx_mb: 31,
    },
    LanguageEntry {
        code: "ms",
        badge: "MS",
        display_name: "Bahasa Melayu",
        pack_id: "id-ms",
        approx_mb: 31,
    },
    LanguageEntry {
        code: "vi",
        badge: "VI",
        display_name: "Tiếng Việt (Vietnamese)",
        pack_id: "vi",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "th",
        badge: "TH",
        display_name: "ไทย (Thai)",
        pack_id: "th-lo",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "lo",
        badge: "LO",
        display_name: "ລາວ (Lao)",
        pack_id: "th-lo",
        approx_mb: 37,
    },
    LanguageEntry {
        code: "km",
        badge: "KM",
        display_name: "ភាសាខ្មែរ (Khmer)",
        pack_id: "en-km",
        approx_mb: 30,
    },
    LanguageEntry {
        code: "my",
        badge: "MY",
        display_name: "မြန်မာ (Burmese)",
        pack_id: "my",
        approx_mb: 36,
    },
    LanguageEntry {
        code: "am",
        badge: "AM",
        display_name: "አማርኛ (Amharic)",
        pack_id: "am",
        approx_mb: 37,
    },
];

pub fn find_language(code: &str) -> Option<&'static LanguageEntry> {
    LANGUAGES
        .iter()
        .find(|entry| entry.code.eq_ignore_ascii_case(code))
}

pub fn default_language() -> &'static LanguageEntry {
    &LANGUAGES[0] // "fr"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_french_and_english_packs() {
        let fr = find_language("fr").expect("French must exist");
        assert_eq!(fr.pack_id, "fr-de");
        assert_eq!(fr.badge, "FR");

        let en = find_language("EN").expect("English must exist case-insensitively");
        assert_eq!(en.pack_id, "en-es-it-pt");
        assert_eq!(en.badge, "EN");
    }

    #[test]
    fn all_catalog_entries_have_non_empty_fields() {
        assert!(LANGUAGES.len() >= 70);
        for lang in LANGUAGES {
            assert!(!lang.code.is_empty());
            assert!(!lang.badge.is_empty());
            assert!(!lang.pack_id.is_empty());
            assert!(lang.approx_mb >= 25);
        }
    }
}

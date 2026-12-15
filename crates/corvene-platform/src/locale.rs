//! The OS locale's country (GHD reads it from Chromium's locale, `lc=XX` in
//! the window URL) for the formatting defaults.
#![allow(unexpected_cfgs)] // `objc` macros probe a `cargo-clippy` feature

/// ISO 3166 country code of the current locale (`NSLocale.countryCode`).
#[cfg(target_os = "macos")]
pub fn country_code() -> Option<String> {
    use std::os::raw::c_char;

    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};

    #[link(name = "Foundation", kind = "framework")]
    unsafe extern "C" {}

    // SAFETY: plain message sends on Foundation classes; the returned string
    // is autoreleased and copied before the pool drains.
    unsafe {
        let pool: *mut Object = msg_send![class!(NSAutoreleasePool), new];
        let locale: *mut Object = msg_send![class!(NSLocale), currentLocale];
        let code: *mut Object = msg_send![locale, countryCode];
        let result = if code.is_null() {
            None
        } else {
            let cstr: *const c_char = msg_send![code, UTF8String];
            if cstr.is_null() {
                None
            } else {
                Some(
                    std::ffi::CStr::from_ptr(cstr)
                        .to_string_lossy()
                        .into_owned(),
                )
            }
        };
        let _: () = msg_send![pool, drain];
        result.filter(|c| c.len() == 2)
    }
}

/// Linux: the territory of the locale Chromium's UI locale comes from, the
/// first set of `LC_ALL`, `LC_MESSAGES`, `LANG` (`en_GB.UTF-8` → `GB`);
/// `C` / `POSIX` have none.
#[cfg(not(any(target_os = "macos", windows)))]
pub fn country_code() -> Option<String> {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let locale = var("LC_ALL")
        .or_else(|| var("LC_MESSAGES"))
        .or_else(|| var("LANG"))?;
    territory(&locale)
}

/// Windows: the region chosen in Settings.
#[cfg(windows)]
pub fn country_code() -> Option<String> {
    crate::windows::country_code()
}

/// `ll_CC[.codeset][@modifier]` → `CC`.
#[cfg(not(any(target_os = "macos", windows)))]
fn territory(locale: &str) -> Option<String> {
    let base = locale.split(['.', '@']).next()?;
    let (_, country) = base.split_once('_')?;
    (country.len() == 2 && country.chars().all(|c| c.is_ascii_alphabetic()))
        .then(|| country.to_ascii_uppercase())
}

#[cfg(all(test, not(any(target_os = "macos", windows))))]
mod tests {
    #[test]
    fn territories() {
        assert_eq!(super::territory("en_GB.UTF-8").as_deref(), Some("GB"));
        assert_eq!(super::territory("de_DE@euro").as_deref(), Some("DE"));
        assert_eq!(super::territory("sr_RS.UTF-8@latin").as_deref(), Some("RS"));
        assert_eq!(super::territory("C.UTF-8"), None);
        assert_eq!(super::territory("POSIX"), None);
    }
}

/// Ordered UI languages. A country/region alone cannot tell us what
/// language a user wants for their menus.
#[cfg(target_os = "macos")]
pub fn preferred_languages() -> Vec<String> {
    use objc::{class, msg_send, runtime::Object, sel, sel_impl};
    // SAFETY: Foundation owns the array and strings. Copy them before
    // draining the pool, and only index within the reported count.
    unsafe {
        let pool: *mut Object = msg_send![class!(NSAutoreleasePool), new];
        let list: *mut Object = msg_send![class!(NSLocale), preferredLanguages];
        let count: usize = msg_send![list, count];
        let mut languages = Vec::new();
        for ix in 0..count {
            let item: *mut Object = msg_send![list, objectAtIndex: ix];
            let value: *const std::os::raw::c_char = msg_send![item, UTF8String];
            if !value.is_null() {
                languages.push(
                    std::ffi::CStr::from_ptr(value)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        let _: () = msg_send![pool, drain];
        languages
    }
}

#[cfg(windows)]
pub fn preferred_languages() -> Vec<String> {
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let mut count = 0;
    let mut size = 0;
    // SAFETY: the first call measures the UTF-16 buffer, including the
    // terminating NUL. The second receives a buffer of that size.
    unsafe {
        let _ = GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut size);
        if size == 0 {
            return Vec::new();
        }
        let mut buffer = vec![0u16; size as usize];
        if GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            Some(windows::core::PWSTR(buffer.as_mut_ptr())),
            &mut size,
        )
        .is_err()
        {
            return Vec::new();
        }
        buffer
            .split(|c| *c == 0)
            .filter(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn preferred_languages() -> Vec<String> {
    ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|s| !s.is_empty())
        .map(|list| list.split(':').map(str::to_owned).collect())
        .unwrap_or_default()
}

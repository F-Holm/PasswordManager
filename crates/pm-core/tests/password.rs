//! Generating passwords.
#![allow(clippy::unwrap_used)]

use std::collections::HashSet;

use pm_core::{ALL_SYMBOLS, Error, MAX_PASSWORD_LENGTH, PasswordOptions, generate_password};

const NOTHING: PasswordOptions = PasswordOptions {
    length: 20,
    digits: false,
    uppercase: false,
    lowercase: false,
    symbols: String::new(),
    exclude_ambiguous: false,
};

fn generate(options: &PasswordOptions) -> String {
    generate_password(options).unwrap().expose().to_owned()
}

#[test]
fn every_enabled_class_appears_even_in_the_shortest_password() {
    let options = PasswordOptions {
        length: 4,
        ..PasswordOptions::default()
    };
    for _ in 0..200 {
        let password = generate(&options);
        assert_eq!(password.len(), 4);
        assert!(password.contains(|c: char| c.is_ascii_digit()));
        assert!(password.contains(|c: char| c.is_ascii_uppercase()));
        assert!(password.contains(|c: char| c.is_ascii_lowercase()));
        assert!(password.contains(|c: char| c.is_ascii_punctuation()));
    }
}

/// Every character that shows up in many long passwords.
fn seen(options: PasswordOptions) -> HashSet<char> {
    let options = PasswordOptions {
        length: MAX_PASSWORD_LENGTH,
        ..options
    };
    (0..40)
        .flat_map(|_| generate(&options).chars().collect::<Vec<_>>())
        .collect()
}

#[test]
fn every_character_of_the_enabled_classes_can_appear_and_no_other() {
    let digits = seen(PasswordOptions {
        digits: true,
        ..NOTHING
    });
    assert_eq!(digits, ('0'..='9').collect());
    let lowercase = seen(PasswordOptions {
        lowercase: true,
        ..NOTHING
    });
    assert_eq!(lowercase, ('a'..='z').collect());
    let alphanumeric = seen(PasswordOptions {
        symbols: String::new(),
        ..PasswordOptions::default()
    });
    assert_eq!(
        alphanumeric,
        ('0'..='z').filter(char::is_ascii_alphanumeric).collect()
    );
    let symbols = seen(PasswordOptions {
        symbols: ALL_SYMBOLS.to_owned(),
        ..NOTHING
    });
    assert_eq!(
        symbols,
        ('!'..='~').filter(char::is_ascii_punctuation).collect()
    );

    let clear = seen(PasswordOptions {
        exclude_ambiguous: true,
        ..PasswordOptions::default()
    });
    assert_eq!(
        clear,
        ('!'..='~')
            .filter(|c| !"0Oo1lI|`'\"".contains(*c))
            .collect()
    );
}

#[test]
fn only_the_listed_symbols_appear() {
    let options = PasswordOptions {
        symbols: "!-_|".to_owned(),
        ..NOTHING
    };
    assert_eq!(seen(options.clone()), "!-_|".chars().collect());
    let clear = seen(PasswordOptions {
        exclude_ambiguous: true,
        ..options
    });
    assert_eq!(clear, "!-_".chars().collect());
}

#[test]
fn repeating_a_symbol_does_not_make_it_more_likely() {
    let options = PasswordOptions {
        length: MAX_PASSWORD_LENGTH,
        symbols: "!!!!!!!!!#".to_owned(),
        ..NOTHING
    };
    let hashes: usize = (0..40)
        .map(|_| generate(&options).matches('#').count())
        .sum();
    // Expected 5100 of 10200; if repetitions counted it would be 1020.
    assert!((4500..=5700).contains(&hashes), "{hashes}");
}

#[test]
fn the_guaranteed_characters_are_not_always_in_front() {
    let options = PasswordOptions {
        length: 4,
        ..PasswordOptions::default()
    };
    let digit_first = (0..200)
        .filter(|_| generate(&options).starts_with(|c: char| c.is_ascii_digit()))
        .count();
    // Expected 50 of 200; without the shuffle it would be all of them.
    assert!((5..=150).contains(&digit_first), "{digit_first}");
}

#[test]
fn impossible_options_are_rejected() {
    let with_length = |length| PasswordOptions {
        length,
        ..PasswordOptions::default()
    };
    let with_symbols = |symbols: &str| PasswordOptions {
        symbols: symbols.to_owned(),
        ..PasswordOptions::default()
    };
    for options in [
        NOTHING,
        with_length(0),
        with_length(3),
        with_length(MAX_PASSWORD_LENGTH + 1),
        with_symbols("!a"),
        with_symbols("!7"),
        with_symbols("! "),
        with_symbols("!\n"),
        with_symbols("!ñ"),
        PasswordOptions {
            exclude_ambiguous: true,
            ..with_symbols("|`")
        },
    ] {
        let result = generate_password(&options);
        assert!(
            matches!(result, Err(Error::InvalidPasswordOptions)),
            "{options:?}"
        );
    }
}

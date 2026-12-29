//! Generating passwords.
#![allow(clippy::unwrap_used)]

use std::collections::HashSet;

use pm_core::{Error, MAX_PASSWORD_LENGTH, PasswordOptions, generate_password};

const NOTHING: PasswordOptions = PasswordOptions {
    length: 20,
    digits: false,
    uppercase: false,
    lowercase: false,
    symbols: false,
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

#[test]
fn every_character_of_the_enabled_classes_can_appear_and_no_other() {
    let seen = |options: PasswordOptions| -> HashSet<char> {
        let options = PasswordOptions {
            length: MAX_PASSWORD_LENGTH,
            ..options
        };
        (0..40)
            .flat_map(|_| generate(&options).chars().collect::<Vec<_>>())
            .collect()
    };
    let digits = seen(PasswordOptions {
        digits: true,
        ..NOTHING
    });
    assert_eq!(digits, ('0'..='9').collect());
    let symbols = seen(PasswordOptions {
        symbols: true,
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
    let all = PasswordOptions::default();
    for options in [
        NOTHING,
        PasswordOptions { length: 0, ..all },
        PasswordOptions { length: 3, ..all },
        PasswordOptions {
            length: MAX_PASSWORD_LENGTH + 1,
            ..all
        },
    ] {
        let result = generate_password(&options);
        assert!(matches!(result, Err(Error::InvalidPasswordOptions)));
    }
}

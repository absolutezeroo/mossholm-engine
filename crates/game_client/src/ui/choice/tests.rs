//! Where the keys go among the choices of a list.

use bevy::input::keyboard::NativeKey;

use super::*;

fn press(key_code: KeyCode, letter: Option<&str>) -> KeyboardInput {
    KeyboardInput {
        key_code,
        logical_key: letter.map_or(Key::Unidentified(NativeKey::Unidentified), |letter| {
            Key::Character(letter.into())
        }),
        state: ButtonState::Pressed,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    }
}

#[test]
fn the_keys_stay_within_the_choices() {
    let words: Vec<String> = (0..20).map(|word| word.to_string()).collect();
    for (key, from, to) in [
        (KeyCode::ArrowDown, 3, 4),
        (KeyCode::ArrowDown, 19, 19),
        (KeyCode::ArrowUp, 0, 0),
        (KeyCode::PageDown, 3, 11),
        (KeyCode::PageDown, 15, 19),
        (KeyCode::PageUp, 3, 0),
        (KeyCode::Home, 9, 0),
        (KeyCode::End, 9, 19),
    ] {
        assert_eq!(
            goes_to(&press(key, None), from, &words),
            Some(to),
            "{key:?}"
        );
    }
    assert_eq!(goes_to(&press(KeyCode::Enter, None), 3, &words), None);
    assert_eq!(goes_to(&press(KeyCode::ArrowDown, None), 0, &[]), None);
}

#[test]
fn a_letter_goes_to_the_next_choice_that_begins_with_it() {
    let words = ["English", "Español", "Français", "Élan"].map(str::to_owned);
    let e = press(KeyCode::KeyE, Some("e"));
    assert_eq!(goes_to(&e, 0, &words), Some(1));
    assert_eq!(goes_to(&e, 1, &words), Some(3), "accents aside");
    assert_eq!(goes_to(&e, 3, &words), Some(0), "round the end");
    let f = press(KeyCode::KeyF, Some("F"));
    assert_eq!(goes_to(&f, 2, &words), Some(2), "the only one");
    assert_eq!(goes_to(&press(KeyCode::KeyZ, Some("z")), 0, &words), None);
    assert_eq!(goes_to(&press(KeyCode::Space, Some(" ")), 0, &words), None);
}

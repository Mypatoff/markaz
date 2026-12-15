//! Logins and passwords the program makes up, so the owner does not have to invent one for every
//! teacher and student. Pure functions; whether a login is still free is checked in
//! `store::users::free_login`.

use rand::Rng;

/// Short, easy words for passwords: Latin letters only, no apostrophes, easy to type on a phone.
const WORDS: [&str; 64] = [
    "olma",
    "anor",
    "nok",
    "uzum",
    "behi",
    "gilos",
    "shaftoli",
    "qovun",
    "tarvuz",
    "limon",
    "kitob",
    "daftar",
    "qalam",
    "maktab",
    "dars",
    "sinf",
    "harf",
    "raqam",
    "quyosh",
    "oy",
    "yulduz",
    "osmon",
    "bulut",
    "yomgir",
    "qor",
    "shamol",
    "dengiz",
    "daryo",
    "kol",
    "tog",
    "bahor",
    "yoz",
    "kuz",
    "qish",
    "lola",
    "atirgul",
    "chinor",
    "terak",
    "bogcha",
    "uy",
    "eshik",
    "deraza",
    "stol",
    "soat",
    "kema",
    "poyezd",
    "samolyot",
    "velosiped",
    "toshbaqa",
    "quyon",
    "ayiq",
    "tulki",
    "bori",
    "sher",
    "fil",
    "zebra",
    "jirafa",
    "delfin",
    "baliq",
    "qush",
    "burgut",
    "lochin",
    "kaptar",
    "asal",
];

/// A new password such as `kitob-482913`: a word and six digits (about 26 bits, plenty with the
/// login guard's wait after wrong tries), easy to read off a slip and type on a phone.
pub fn new_password() -> String {
    let mut rng = rand::rng();
    let word = WORDS[rng.random_range(0..WORDS.len())];
    let number: u32 = rng.random_range(0..1_000_000);
    format!("{word}-{number:06}")
}

/// A login made from a name: `Dilnoza Karimova` gives `dilnoza.k`, `Karimova Dilnoza` gives
/// `karimova.d`, Cyrillic is written in Latin letters (`Дилноза` gives `dilnoza`) and apostrophes
/// are dropped (`G'ulom` gives `gulom`). `fallback` (such as `teacher`) is used when the name has no
/// usable letters. Always a valid login (3 to 32 of `a-z 0-9 .`).
pub fn login_from_name(full_name: &str, fallback: &str) -> String {
    let words: Vec<String> = full_name
        .split_whitespace()
        .map(latin)
        .filter(|w| !w.is_empty())
        .collect();
    let login = match words.as_slice() {
        [] => String::new(),
        [only] => cut(only, 20),
        [first, second, ..] => {
            let initial = second.chars().next().unwrap_or_default();
            format!("{}.{initial}", cut(first, 20))
        }
    };
    if login.chars().count() < 3 {
        format!("{fallback}{login}")
    } else {
        login
    }
}

/// The logins to try, in order, until one is free: `aziz.k`, `aziz.k2`, `aziz.k3`...
pub fn candidates(base: &str) -> impl Iterator<Item = String> + '_ {
    std::iter::once(base.to_owned()).chain((2..).map(move |n| format!("{base}{n}")))
}

fn cut(word: &str, max: usize) -> String {
    word.chars().take(max).collect()
}

/// One word in lower-case Latin letters and digits; everything else is left out.
fn latin(word: &str) -> String {
    let mut out = String::new();
    for c in word.chars().flat_map(char::to_lowercase) {
        match c {
            'a'..='z' | '0'..='9' => out.push(c),
            _ => out.push_str(cyrillic(c)),
        }
    }
    out
}

/// Uzbek and Russian Cyrillic letters in the Uzbek Latin way (`х` is `x`, `ж` is `j`); any other
/// sign (apostrophes, hyphens, accents) gives nothing.
fn cyrillic(c: char) -> &'static str {
    match c {
        'а' => "a",
        'б' => "b",
        'в' => "v",
        'г' | 'ғ' => "g",
        'д' => "d",
        'е' | 'э' => "e",
        'ё' => "yo",
        'ж' => "j",
        'з' => "z",
        'и' | 'ы' => "i",
        'й' => "y",
        'к' => "k",
        'қ' => "q",
        'л' => "l",
        'м' => "m",
        'н' => "n",
        'о' | 'ў' => "o",
        'п' => "p",
        'р' => "r",
        'с' => "s",
        'т' => "t",
        'у' => "u",
        'ф' => "f",
        'х' => "x",
        'ҳ' => "h",
        'ц' => "ts",
        'ч' => "ch",
        'ш' | 'щ' => "sh",
        'ю' => "yu",
        'я' => "ya",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::valid_login;

    #[test]
    fn logins_come_from_the_name() {
        assert_eq!(login_from_name("Dilnoza Karimova", "t"), "dilnoza.k");
        assert_eq!(login_from_name("  Karimova   Dilnoza  ", "t"), "karimova.d");
        assert_eq!(login_from_name("G'ulomov Oʻtkir", "t"), "gulomov.o");
        assert_eq!(login_from_name("Дилноза Каримова", "t"), "dilnoza.k");
        assert_eq!(login_from_name("Шаҳзода Хўжаева", "t"), "shahzoda.x");
        assert_eq!(login_from_name("Александр", "t"), "aleksandr");
        assert_eq!(login_from_name("Ali", "t"), "ali");
    }

    #[test]
    fn short_or_empty_names_get_the_fallback() {
        assert_eq!(login_from_name("Bo", "student"), "studentbo");
        assert_eq!(login_from_name("Al B", "student"), "al.b");
        assert_eq!(login_from_name("", "student"), "student");
        assert_eq!(login_from_name("!!! ---", "teacher"), "teacher");
    }

    #[test]
    fn made_up_logins_are_always_valid() {
        for name in [
            "Dilnoza Karimova",
            "Шаҳзода",
            "",
            "Muhammadabdulazizxon Abdurahmonov-Toshkentiy",
            "李 小龙",
            "O'g'iloy",
        ] {
            let login = login_from_name(name, "student");
            assert!(valid_login(&login), "{name:?} gave {login:?}");
            let last = candidates(&login).nth(99).unwrap();
            assert!(valid_login(&last), "{last:?}");
        }
    }

    #[test]
    fn taken_logins_get_a_number() {
        let first: Vec<String> = candidates("aziz.k").take(3).collect();
        assert_eq!(first, ["aziz.k", "aziz.k2", "aziz.k3"]);
    }

    #[test]
    fn passwords_are_a_word_and_six_digits() {
        let a = new_password();
        let (word, digits) = a.split_once('-').unwrap();
        assert!(WORDS.contains(&word));
        assert_eq!(digits.len(), 6);
        assert!(digits.chars().all(|c| c.is_ascii_digit()));
        assert!(a.len() >= crate::auth::MIN_PASSWORD_LEN);
        // Random: twenty in a row are not all the same.
        let many: std::collections::HashSet<String> = (0..20).map(|_| new_password()).collect();
        assert!(many.len() > 1);
    }

    #[test]
    fn the_words_are_plain() {
        let unique: std::collections::HashSet<&str> = WORDS.iter().copied().collect();
        assert_eq!(unique.len(), WORDS.len(), "no word twice");
        assert!(
            WORDS
                .iter()
                .all(|w| w.chars().all(|c| c.is_ascii_lowercase()))
        );
    }
}

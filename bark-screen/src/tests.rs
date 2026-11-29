extern crate std;

use std::string::String;
use std::vec::Vec;

use super::*;

const FIXED: Fixed<'static> = Fixed {
    id: b"bae6e6cbf4f5",
    image: "node",
    version: 12,
    discharge_bench: false,
};

fn texts(state: &State, up_min: u32) -> Vec<String> {
    lines(&FIXED, state, up_min, None)
        .iter()
        .flatten()
        .map(|(t, _)| String::from_utf8(t.bytes().to_vec()).unwrap())
        .collect()
}

/// 2026-11-05 12:35:19 UTC: as UTC, at UTC+02:00, at UTC−03:30 and at
/// UTC+14:00, past midnight.
const AT: u64 = 1_793_882_119;
const CLOCKS: [Option<Clock>; 4] = [
    Some(Clock {
        utc_s: AT,
        offset_min: None,
    }),
    Some(Clock {
        utc_s: AT,
        offset_min: Some(120),
    }),
    Some(Clock {
        utc_s: AT,
        offset_min: Some(-210),
    }),
    Some(Clock {
        utc_s: AT,
        offset_min: Some(14 * 60),
    }),
];

#[test]
fn the_time_as_utc_or_local_with_the_offset() {
    let shown: Vec<String> = CLOCKS
        .iter()
        .map(|c| {
            let t = lines(&FIXED, &State::default(), 0, *c);
            let (last, _) = t.iter().flatten().last().unwrap();
            String::from_utf8(last.bytes().to_vec()).unwrap()
        })
        .collect();
    assert_eq!(
        shown,
        [
            "TIME   12:35 UTC",
            "TIME   14:35 +02",
            "TIME 09:05 -0330",
            "TIME   02:35 +14"
        ]
    );
    // Unknown, no line.
    assert_eq!(
        texts(&State::default(), 0).last().unwrap(),
        "UP         0 MIN"
    );
}

#[test]
fn a_sleepy_carried_node_on_battery() {
    let state = State {
        starting: false,
        placed: true,
        sleepy: true,
        anchored: true,
        carried: true,
        battery: Battery::Percent(73),
        battery_left: Some(Left::from_minutes(41 * 24 * 60 + 5)),
        heard: 5,
        strong: 4,
        both_ways: 2,
        phone: Phone::Private,
        getting: None,
        hold: Some(Hold::Relay),
    };
    assert_eq!(
        texts(&state, 12),
        [
            "SLEEPY ANCHORED ",
            "ID  BAE6E6CBF4F5",
            "NODE         V12",
            "PHONE    PRIVATE",
            "KNOWN      5/4/2",
            "BATTERY  73%/41D",
            "UP        12 MIN",
        ]
    );
}

/// The battery's line: the level and how long it lasts, in minutes,
/// hours to two days, then days; the level alone without an estimate;
/// and every level with every time fits beside its label.
#[test]
fn the_battery_and_how_long_it_lasts() {
    let line = |battery, minutes: Option<u32>| {
        let state = State {
            battery,
            battery_left: minutes.map(Left::from_minutes),
            ..State::default()
        };
        texts(&state, 0)
            .into_iter()
            .find(|t| t.starts_with("BATTERY") || t.starts_with("POWER"))
            .unwrap()
    };
    let (h, d) = (60, 24 * 60);
    assert_eq!(
        line(Battery::Percent(90), Some(3 * d + 5 * h)),
        "BATTERY   90%/3D"
    );
    assert_eq!(
        line(Battery::Percent(10), Some(7 * h + 59)),
        "BATTERY   10%/7H"
    );
    assert_eq!(line(Battery::Percent(55), Some(47 * h)), "BATTERY  55%/47H");
    assert_eq!(line(Battery::Low, Some(45)), "BATTERY  LOW/45M");
    assert_eq!(
        line(Battery::Percent(100), Some(400 * d)),
        "BATTERY 100%/99D"
    );
    assert_eq!(line(Battery::Percent(90), None), "BATTERY      90%");
    assert_eq!(line(Battery::Low, None), "BATTERY      LOW");
    assert_eq!(line(Battery::Usb, None), "POWER        USB");
    for p in 0..=100 {
        for m in [0, 59, 60, 47 * h + 59, 48 * h, 99 * d, u32::MAX] {
            for battery in [Battery::Percent(p), Battery::Low] {
                let t = line(battery, Some(m));
                let left = std::format!("{}", Left::from_minutes(m));
                assert_eq!(t.len(), LINE, "{t}");
                assert!(t.starts_with("BATTERY "), "{t}");
                assert!(t.ends_with(&std::format!("/{left}")), "{t}");
                assert!(t.bytes().all(|c| glyph(c).is_some()), "{t}");
            }
        }
    }
}

/// The image a node gathers, under the one it runs: its version and the
/// blocks it holds of all.
#[test]
fn a_relay_gathering_an_image() {
    let state = State {
        placed: true,
        battery: Battery::Usb,
        getting: Some(Getting {
            version: 14,
            complete: 14,
            blocks: 31,
        }),
        ..State::default()
    };
    assert_eq!(
        texts(&state, 0),
        [
            "FIXED RELAY     ",
            "ID  BAE6E6CBF4F5",
            "NODE         V12",
            "GET V14    14/31",
            "PHONE   UNPAIRED",
            "KNOWN      0/0/0",
            "POWER        USB",
            "UP         0 MIN",
        ]
    );
}

#[test]
fn a_relay_starting_without_a_place() {
    let state = State {
        starting: true,
        battery: Battery::Usb,
        ..State::default()
    };
    assert_eq!(
        texts(&state, 0),
        [
            "RELAY NO PLACE  ",
            "STARTING        ",
            "ID  BAE6E6CBF4F5",
            "NODE         V12",
            "PHONE   UNPAIRED",
            "KNOWN      0/0/0",
            "POWER        USB",
            "UP         0 MIN",
        ]
    );
}

#[test]
fn a_fixed_relay_on_usb() {
    let state = State {
        placed: true,
        battery: Battery::Usb,
        heard: 12,
        strong: 9,
        both_ways: 3,
        ..State::default()
    };
    let shown = lines(&FIXED, &state, 90, CLOCKS[1]);
    let shown: Vec<String> = shown
        .iter()
        .flatten()
        .map(|(t, _)| String::from_utf8(t.bytes().to_vec()).unwrap())
        .collect();
    assert_eq!(
        shown,
        [
            "FIXED RELAY     ",
            "ID  BAE6E6CBF4F5",
            "NODE         V12",
            "PHONE   UNPAIRED",
            "KNOWN     12/9/3",
            "POWER        USB",
            "UP        90 MIN",
            "TIME   14:35 +02",
        ]
    );
}

/// The header of each role, a sleepy node's place not shown.
#[test]
fn the_role_and_the_place() {
    let role = |sleepy, anchored, placed, carried| {
        let state = State {
            sleepy,
            anchored,
            placed,
            carried,
            ..State::default()
        };
        String::from(texts(&state, 0)[0].trim_end())
    };
    assert_eq!(role(false, false, true, false), "FIXED RELAY");
    assert_eq!(role(false, false, true, true), "CARRIED RELAY");
    assert_eq!(role(false, false, false, false), "RELAY NO PLACE");
    for (placed, carried) in [(false, false), (true, false), (true, true)] {
        assert_eq!(role(true, true, placed, carried), "SLEEPY ANCHORED");
        assert_eq!(role(true, false, placed, carried), "SLEEPY NO ANCHOR");
    }
}

#[test]
fn uptime_in_minutes_hours_and_days() {
    let up = |m| texts(&State::default(), m).last().unwrap().clone();
    assert_eq!(up(119), "UP       119 MIN");
    assert_eq!(up(120), "UP       2 HOURS");
    assert_eq!(up(48 * 60 - 1), "UP      47 HOURS");
    assert_eq!(up(48 * 60), "UP        2 DAYS");
}

/// Every line of every state fits across the panel, every character in
/// it is in the font, and the lines stay on the panel.
#[test]
fn every_line_fits_and_is_drawable() {
    // The counts at the neighbour table's size, 64
    // (`bark_proto::tables::neighbours::NEIGHBOURS`), and the longest role.
    let widest = State {
        starting: true,
        sleepy: true,
        battery: Battery::NotRead,
        heard: 64,
        strong: 64,
        both_ways: 64,
        getting: Some(Getting {
            version: 999,
            complete: 47,
            blocks: 48,
        }),
        ..State::default()
    };
    let relay = State {
        sleepy: false,
        ..widest
    };
    assert_eq!(texts(&widest, 0)[4], "GET V999   47/48");
    assert_eq!(texts(&widest, 0)[6], "KNOWN   64/64/64");
    let pairing = State {
        phone: Phone::Code(999_999),
        ..widest
    };
    for state in [widest, relay, pairing, State::default()] {
        for (up, clock) in [0, 119, 47 * 60, u32::MAX].into_iter().zip(CLOCKS) {
            for (t, y) in lines(&FIXED, &state, up, clock).iter().flatten() {
                assert_eq!(t.bytes().len(), LINE, "{:?}", t.bytes());
                assert!(text_width(t.bytes().len(), SCALE) <= WIDTH);
                assert!(y + line_height(SCALE) <= HEIGHT);
                for &c in t.bytes() {
                    assert!(glyph(c).is_some(), "no glyph for {}", c as char);
                }
            }
        }
    }
}

/// The picture is the lines drawn: something black in each line's band,
/// white outside them but for the buttons' labels in the margins.
#[test]
fn the_picture_is_the_lines() {
    let state = State {
        hold: Some(Hold::Sleepy),
        ..State::default()
    };
    let mut p = Picture::white();
    draw(&mut p, Face::Lines, &FIXED, &state, 3, CLOCKS[0]);
    let rows: Vec<usize> = lines(&FIXED, &state, 3, CLOCKS[0])
        .iter()
        .flatten()
        .map(|(_, y)| *y)
        .collect();
    let inked = |y: usize| (0..WIDTH).any(|x| p.black(x, y));
    for &y in &rows {
        assert!(
            (y..y + line_height(SCALE)).any(inked),
            "line at {y} is blank"
        );
    }
    let last = rows.last().unwrap() + line_height(SCALE);
    let label = LABEL_SCALE * 7;
    assert!(!(last..ROLE_TOP).any(inked));
    assert!(!(REBOOT_TOP + label..rows[0]).any(inked));
    assert!((ROLE_TOP..ROLE_TOP + label).any(inked));
    assert!((REBOOT_TOP..REBOOT_TOP + label).any(inked));
    // Drawing again over an old picture leaves nothing of it.
    let mut q = Picture::white();
    draw(
        &mut q,
        Face::Lines,
        &FIXED,
        &State { heard: 9, ..state },
        3,
        None,
    );
    draw(&mut q, Face::Lines, &FIXED, &state, 3, CLOCKS[0]);
    assert!(q.bytes == p.bytes);
}

#[test]
fn line_width_and_count() {
    assert_eq!(line_chars(2), 16);
    assert_eq!(text_width(16, 2), 190);
}

/// Every line starts at the same left margin, and a value ends at the
/// same right margin, the time's included.
#[test]
fn lines_align_left_and_values_right() {
    let state = State {
        placed: true,
        battery: Battery::Percent(7),
        heard: 3,
        ..State::default()
    };
    let margin = (WIDTH - text_width(LINE, SCALE)) / 2;
    for clock in CLOCKS {
        let mut p = Picture::white();
        draw(&mut p, Face::Lines, &FIXED, &state, 5, clock);
        for (t, y) in lines(&FIXED, &state, 5, clock).iter().flatten() {
            let band = *y..*y + line_height(SCALE);
            let inked = |x: usize| band.clone().any(|y| p.black(x, y));
            let left = (0..WIDTH).find(|&x| inked(x)).unwrap();
            // A glyph's first column may be blank: within one cell.
            assert!(
                left >= margin && left < margin + CELL * SCALE,
                "{:?} at {left}",
                t.bytes()
            );
            let right = (0..WIDTH).rev().find(|&x| inked(x)).unwrap();
            if t.bytes()[LINE - 1] != b' ' {
                assert!(right < WIDTH - margin && right >= WIDTH - margin - CELL * SCALE);
            }
        }
    }
}

/// The header, the role and `STARTING` while it shows, stands apart by
/// the gap; the rows below it follow one another, the first the ID.
#[test]
fn the_header_stands_apart() {
    for starting in [false, true] {
        let state = State {
            starting,
            ..State::default()
        };
        let shown = lines(&FIXED, &state, 0, CLOCKS[0]);
        let shown: Vec<&(Text, usize)> = shown.iter().flatten().collect();
        let header = if starting { 2 } else { 1 };
        let ys: Vec<usize> = shown.iter().map(|(_, y)| *y).collect();
        for i in 1..ys.len() {
            let gap = if i == header { GAP } else { 0 };
            assert_eq!(ys[i], ys[i - 1] + line_height(SCALE) + gap);
        }
        assert!(shown[header].0.bytes().starts_with(b"ID  "));
        assert_eq!(ys[0], TOP);
    }
}

/// The phone's line: none, paired, or the code to type while one pairs,
/// six digits with its leading zeros.
#[test]
fn the_phone_paired_or_its_code() {
    let phone = |phone| {
        texts(
            &State {
                phone,
                ..State::default()
            },
            0,
        )[3]
        .clone()
    };
    assert_eq!(phone(Phone::Unpaired), "PHONE   UNPAIRED");
    assert_eq!(phone(Phone::Private), "PHONE    PRIVATE");
    assert_eq!(phone(Phone::Public), "PHONE     PUBLIC");
    assert_eq!(phone(Phone::Code(42)), "PAIR CODE 000042");
    assert_eq!(phone(Phone::Code(999_999)), "PAIR CODE 999999");
    // More than one paired: the count, at most eight, and the setting.
    let three = |private| Phone::Phones { count: 3, private };
    assert_eq!(phone(three(false)), "3 PHONES  PUBLIC");
    assert_eq!(phone(three(true)), "3 PHONES PRIVATE");
    assert_eq!(phone(Phone::Confirm(7)), "CONFIRM   000007");
    assert_eq!(phone(Phone::Full), "PHONES      FULL");
}

/// Under the code: the ID, but for a pairing code or a change's and a
/// pairing refused for want of room, which a person at the node acts on.
#[test]
fn the_code_s_line() {
    let line = |phone| {
        let t = code_line(
            &FIXED,
            &State {
                phone,
                ..State::default()
            },
        );
        String::from_utf8(t.bytes().to_vec()).unwrap()
    };
    let id = line(Phone::Unpaired);
    assert!(id.starts_with("ID"), "{id}");
    assert_eq!(line(Phone::Public), id);
    assert_eq!(
        line(Phone::Phones {
            count: 2,
            private: true
        }),
        id
    );
    assert_eq!(line(Phone::Code(5)), "PAIR CODE 000005");
    assert_eq!(line(Phone::Confirm(5)), "CONFIRM   000005");
    assert_eq!(line(Phone::Full), "PHONES      FULL");
}

/// Beside each button, what it does: the reset button reboots; the user
/// button shows the node's state from the code and, held, gives the role
/// the core names from the lines, or has no label there where a hold would
/// not be taken.
#[test]
fn the_buttons_labelled() {
    let label = |face, state: State| labels(face, &state).map(|(t, _)| t).collect::<Vec<_>>();
    let relay = State {
        hold: Some(Hold::Sleepy),
        ..State::default()
    };
    assert_eq!(label(Face::Lines, relay), ["REBOOT", "SLEEP (3s)"]);
    let sleepy = State {
        sleepy: true,
        hold: Some(Hold::Relay),
        ..State::default()
    };
    assert_eq!(label(Face::Lines, sleepy), ["REBOOT", "WAKE (3s)"]);
    // On battery at its low level a hold is not taken.
    let low = State {
        sleepy: true,
        battery: Battery::Low,
        hold: None,
        ..State::default()
    };
    assert_eq!(label(Face::Lines, low), ["REBOOT"]);
    for state in [relay, sleepy, low] {
        assert_eq!(label(Face::Code, state), ["REBOOT", "INFO"]);
    }
    for face in [Face::Code, Face::Lines] {
        for (t, _) in labels(face, &relay) {
            assert!(t.bytes().all(|c| glyph(c).is_some()));
        }
        // At the left edge, in the margins.
        let mut p = Picture::white();
        draw(&mut p, face, &FIXED, &relay, 3, CLOCKS[1]);
        for top in [REBOOT_TOP, ROLE_TOP] {
            let rows = top..top + GLYPH_HEIGHT * LABEL_SCALE;
            let left = (0..WIDTH).find(|&x| rows.clone().any(|y| p.black(x, y)));
            assert_eq!(left, Some(LABEL_LEFT));
        }
        if let (Face::Lines, Some(path)) = (face, std::env::var_os("BARK_SCREEN_LINES")) {
            std::fs::write(path, crate::qr::tests::pbm(&p)).unwrap();
        }
    }
    // With no hold taken, nothing beside the user button on the lines.
    let mut p = Picture::white();
    draw(&mut p, Face::Lines, &FIXED, &low, 3, CLOCKS[1]);
    let rows = ROLE_TOP..ROLE_TOP + GLYPH_HEIGHT * LABEL_SCALE;
    assert!(!(0..WIDTH).any(|x| rows.clone().any(|y| p.black(x, y))));
    // On the code nothing but a label is beside one, and the labels are
    // out of the code's quiet zone.
    let mut only = Picture::white();
    for (t, top) in labels(Face::Code, &State::default()) {
        assert!(t.len() <= CODE_LABEL);
        only.label(t.as_bytes(), top);
    }
    let mut p = Picture::white();
    draw(&mut p, Face::Code, &FIXED, &State::default(), 3, None);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            if by_code_label(x, y) {
                assert_eq!(p.black(x, y), only.black(x, y), "({x}, {y})");
            } else {
                assert!(!only.black(x, y), "({x}, {y})");
            }
        }
    }
    let quiet = crate::qr::QUIET * crate::qr::MODULE;
    assert!(REBOOT_TOP + GLYPH_HEIGHT * LABEL_SCALE < crate::qr::TOP - quiet);
    assert!(crate::qr::TOP + crate::qr::SIDE + quiet <= ROLE_TOP);
}

/// The one lowercase letter is its own, not the capital.
#[test]
fn a_lowercase_s() {
    assert_ne!(glyph(b's'), glyph(b'S'));
    assert_eq!(glyph(b'a'), glyph(b'A'));
}

/// A discharge bench build says so on the lines and under the code, so
/// that it is not taken for a node.
#[test]
fn a_discharge_bench_build_says_so() {
    let bench = Fixed {
        discharge_bench: true,
        ..FIXED
    };
    let shown: Vec<String> = lines(&bench, &State::default(), 0, None)
        .iter()
        .flatten()
        .map(|(t, _)| String::from_utf8(t.bytes().to_vec()).unwrap())
        .collect();
    assert!(shown.iter().any(|l| l.trim_end() == BENCH));
    let under = code_line(&bench, &State::default());
    assert_eq!(
        String::from_utf8(under.bytes().to_vec())
            .unwrap()
            .trim_end(),
        BENCH
    );
}

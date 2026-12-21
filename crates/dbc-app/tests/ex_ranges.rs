use dbc_app::palette::ex::{
    Addr, ExCtx, ExError, LineRange, RangeSpec, parse_addr, parse_range, resolve, resolve_dest,
    resolve_with_note,
};
use proptest::prelude::*;

fn ctx(
    cursor_line: usize,
    len_lines: usize,
    visual: Option<std::ops::RangeInclusive<usize>>,
) -> ExCtx {
    ExCtx {
        cursor_line,
        len_lines,
        visual,
    }
}

#[test]
fn parses_ranges_and_trailing_text() {
    assert_eq!(parse_range("d"), Ok((None, "d")));
    assert_eq!(parse_range("%d"), Ok((Some(RangeSpec::Whole), "d")));
    assert_eq!(
        parse_range("2,3d"),
        Ok((Some(RangeSpec::Two(Addr::Line(2), Addr::Line(3))), "d"))
    );
    assert_eq!(
        parse_range(".,+1d"),
        Ok((
            Some(RangeSpec::Two(
                Addr::Current,
                Addr::Offset(Box::new(Addr::Current), 1)
            )),
            "d"
        ))
    );
    assert_eq!(
        parse_range("'<,'>d"),
        Ok((Some(RangeSpec::Two(Addr::MarkStart, Addr::MarkEnd)), "d"))
    );
    assert_eq!(
        parse_range("1,$+1d"),
        Ok((
            Some(RangeSpec::Two(
                Addr::Line(1),
                Addr::Offset(Box::new(Addr::Last), 1)
            )),
            "d"
        ))
    );
    assert_eq!(
        parse_range("4"),
        Ok((Some(RangeSpec::One(Addr::Line(4))), ""))
    );
}

#[test]
fn parses_bare_offsets_and_semicolon() {
    assert_eq!(
        parse_range("+2d"),
        Ok((
            Some(RangeSpec::One(Addr::Offset(Box::new(Addr::Current), 2))),
            "d"
        ))
    );
    assert_eq!(
        parse_range("-d"),
        Ok((
            Some(RangeSpec::One(Addr::Offset(Box::new(Addr::Current), -1))),
            "d"
        ))
    );
    assert_eq!(
        parse_range("1;3d"),
        Ok((Some(RangeSpec::Two(Addr::Line(1), Addr::Line(3))), "d"))
    );
    assert_eq!(
        parse_addr("$-2"),
        Ok(Some((Addr::Offset(Box::new(Addr::Last), -2), "")))
    );
}

#[test]
fn resolves_ranges_and_swaps_backwards() {
    let c = ctx(2, 5, Some(1..=3));
    let def = LineRange { start: 2, end: 2 };
    assert_eq!(resolve(None, def, &c), Ok(def));
    assert_eq!(
        resolve(Some(&RangeSpec::Whole), def, &c),
        Ok(LineRange { start: 0, end: 4 })
    );
    assert_eq!(
        resolve(Some(&RangeSpec::One(Addr::Line(4))), def, &c),
        Ok(LineRange { start: 3, end: 3 })
    );
    assert_eq!(
        resolve_with_note(Some(&RangeSpec::Two(Addr::Line(3), Addr::Line(2))), def, &c),
        Ok((LineRange { start: 1, end: 2 }, true))
    );
    assert_eq!(
        resolve_with_note(
            Some(&RangeSpec::Two(Addr::MarkStart, Addr::MarkEnd)),
            def,
            &c
        ),
        Ok((LineRange { start: 1, end: 3 }, false))
    );
}

#[test]
fn resolve_dest_allows_zero_and_end() {
    let c = ctx(2, 5, None);
    assert_eq!(resolve_dest(&Addr::Line(0), &c), Ok(0));
    assert_eq!(resolve_dest(&Addr::Current, &c), Ok(3));
    assert_eq!(resolve_dest(&Addr::Last, &c), Ok(5));
    assert_eq!(
        resolve_dest(&Addr::Line(6), &c),
        Err(ExError::PastEnd(6, 5))
    );
    assert_eq!(
        resolve_dest(&Addr::Offset(Box::new(Addr::Line(0)), -1), &c),
        Err(ExError::InvalidRange)
    );
}

#[test]
fn invalid_ranges_error_cleanly() {
    let c = ctx(2, 5, None);
    let def = LineRange { start: 2, end: 2 };
    for input in ["'x", "'", "1,", "999999999999999999999999999999"] {
        assert_eq!(parse_range(input), Err(ExError::InvalidRange), "{input}");
    }
    assert_eq!(
        resolve(Some(&RangeSpec::One(Addr::Line(0))), def, &c),
        Err(ExError::InvalidRange)
    );
    assert_eq!(
        resolve(Some(&RangeSpec::One(Addr::Line(9))), def, &c),
        Err(ExError::PastEnd(9, 5))
    );
    assert_eq!(
        resolve(
            Some(&RangeSpec::Two(
                Addr::Line(1),
                Addr::Offset(Box::new(Addr::Last), 1)
            )),
            def,
            &c
        ),
        Err(ExError::PastEnd(6, 5))
    );
    assert_eq!(
        resolve(
            Some(&RangeSpec::Two(Addr::MarkStart, Addr::MarkEnd)),
            def,
            &c
        ),
        Err(ExError::NoVisual)
    );
    assert_eq!(
        resolve(Some(&RangeSpec::Whole), def, &ctx(0, 0, None)),
        Err(ExError::InvalidRange)
    );
}

proptest! {
    #[test]
    fn random_parse_range_never_panics(input in "\\PC{0,32}") {
        let _ = parse_range(&input);
    }

    #[test]
    fn random_resolve_stays_in_bounds(
        len_lines in 1usize..50,
        cursor_line in 0usize..50,
        a in 0usize..60,
        b in 0usize..60,
    ) {
        let c = ctx(cursor_line.min(len_lines - 1), len_lines, None);
        let def = LineRange { start: 0, end: 0 };
        if let Ok(r) = resolve(Some(&RangeSpec::Two(Addr::Line(a), Addr::Line(b))), def, &c) {
            prop_assert!(r.start <= r.end);
            prop_assert!(r.end < len_lines);
        }
    }
}

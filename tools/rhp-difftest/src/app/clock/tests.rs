use super::*;

fn masked(start: i64, end: i64, other: i64, text: &str) -> String {
    let c = Clock::new(
        Window { start, end },
        Window {
            start: 0,
            end: other,
        },
    );
    let out = c.mask(text.as_bytes());
    String::from_utf8(out.unwrap_or_else(|| text.into())).unwrap()
}

#[test]
fn only_times_of_the_run_are_masked() {
    // 1798247932 is 2026-12-26 01:18:52 UTC.
    let t = 1_798_247_932;
    let m = |s: &str| masked(t, t + 10, 12, s);
    assert_eq!(m("a 1798247932;"), "a <NOW>;");
    assert_eq!(
        m("1798247942.123 1798247931 1798248243"),
        "<NOW> 1798247931 1798248243"
    );
    assert_eq!(m("i:1798251535;"), "i:<NOW+3600>;");
    assert_eq!(m("i:1798334333;"), "i:<NOW+86400>;");
    assert_eq!(m("%3A1798247932"), "%3A<NOW>");
    assert_eq!(m("id91798247932"), "id91798247932");
    assert_eq!(m("2026-12-26 01:18:55"), "<DTNOW>");
    assert_eq!(m("2026-12-26T01:18:55+00:00"), "<DTNOW>+00:00");
    assert_eq!(m("2026-12-26T01%3A18%3A55"), "<DTNOW>");
    assert_eq!(m("Sat, 26 Dec 2026 01:18:55 GMT"), "<DATENOW> GMT");
    assert_eq!(m("exp%7C1798247950%7C"), "exp%7C<NOW>%7C");
    assert_eq!(m("December 26, 2026 1:18 am"), "<MINUTENOW>");
    assert_eq!(m("Sat, 26 Dec 2026 - 01:19"), "Sat, <MINUTENOW>");
    assert_eq!(m("01:18, 26 December 2026"), "<MINUTENOW>");
    assert_eq!(m("20261226011855"), "<TSNOW>");
    assert_eq!(m("20260101120000"), "20260101120000");
    assert_eq!(m("26 Dec 2026 - 01:17"), "26 Dec 2026 - 01:17");
    assert_eq!(m("January 2, 2026 1:18 am"), "January 2, 2026 1:18 am");
    // The app's own dates stay.
    for s in [
        "2026-01-01 12:00:00",
        "Thu, 01 Jan 2026 12:00:00",
        "2026-12-26 01:18:51",
    ] {
        assert_eq!(m(s), s);
    }
}

#[test]
fn long_runs_do_not_guess_the_offset() {
    let t = 1_798_247_932;
    assert_eq!(masked(t, t + 10, 90, "1798251535"), "<LATER>");
    assert_eq!(masked(t, t + 90, 10, "1798251535"), "<LATER>");
}

#[test]
fn utc_dates() {
    let at = |y, m, d| utc(y, m, [d, "00", "00", "00"]).unwrap();
    assert_eq!(at("1970", 1, "01"), 0);
    assert_eq!(at("2024", 2, "29"), 1_709_164_800);
    assert_eq!(at("2024", 3, "01"), 1_709_251_200);
    assert_eq!(at("2026", 12, "26"), 1_798_243_200);
}

#[test]
fn times_from_before_the_run_stay() {
    let t = 1_798_247_932;
    let w = |start| Window {
        start,
        end: start + 10,
    };
    let mut c = Clock::new(w(t), w(t - 400));
    // The last one is in the other engine's run, and t + 3 in this one.
    c.know(b"('next','2026-12-26 01:18:55'),1798334330;1798247540;");
    let out = c.mask(b"1798247935 1798334330 1798334332 1798247540 1798247541");
    assert_eq!(
        out.unwrap(),
        b"<NOW> 1798334330 <NOW+86400> <NOW> 1798247541"
    );
}

#[test]
fn a_minute_from_before_that_a_run_started_in() {
    let t = 1_798_247_932; // 01:18:52
    let w = |start| Window {
        start,
        end: start + 10,
    };
    // Stored at 01:18:30; one engine's run started in that minute, the
    // other's later. Both must print it alike.
    for (mine, other) in [(t, t + 200), (t + 200, t)] {
        let mut c = Clock::new(w(mine), w(other));
        c.know(b"2026-12-26 01:18:30");
        let out = c.mask(b"December 26, 2026 1:18 am").unwrap();
        assert_eq!(out, b"<MINUTENOW>");
    }
}

use obim_canvas::{
    geometry::{Camera, Rect, pt},
    ink::{InkError, Sample, StrokeBuilder, Tilt},
};
use std::time::Duration;

fn sample(x: f64, ms: u64) -> Sample {
    Sample::new(pt(x, 12.25), Duration::from_millis(ms))
}

const TILT: Tilt = Tilt {
    altitude: 0.62,
    azimuth: -0.5,
};

#[test]
fn coalesced_measurements_replace_predictions_without_reordering_real_points() {
    let mut pen = StrokeBuilder::default();
    let first = [sample(0., 0), sample(0.1, 1)];
    let guesses = [sample(3., 4), sample(5., 6)];
    assert_eq!(pen.extend(&first, &guesses).unwrap(), 0..2);
    assert_eq!(pen.predicted(), guesses);
    let next = [sample(0.6, 2), sample(0.9, 2), sample(1.3, 3)];
    let tail = [sample(20., 7)];
    assert_eq!(pen.extend(&next, &tail).unwrap(), 2..5);
    assert_eq!(pen.measured(), [first.as_slice(), &next].concat());
    assert_eq!(pen.predicted(), tail);
    assert_eq!(
        pen.correct(5, Some(0.5), None),
        Err(InkError::UnknownSample)
    );
    let finished = pen.finish().unwrap();
    assert_eq!(finished.samples(), [first.as_slice(), &next].concat());
    assert_eq!(
        finished.bounds(),
        Rect::new(first[0].position, next[2].position)
    );
    assert!(!finished.hit_test(tail[0].position, 1.));
}

#[test]
fn pressure_is_optional_zero_is_real_and_delayed_corrections_survive_pen_up() {
    let mut pen = StrokeBuilder::default();
    let mut second = sample(10., 10);
    second.pressure = Some(0.);
    pen.extend(&[sample(0., 0), second], &[]).unwrap();
    assert_eq!(pen.measured()[0].pressure, None);
    assert_eq!(pen.measured()[1].pressure, Some(0.));
    pen.correct(0, Some(0.3), Some(TILT)).unwrap();
    let mut stroke = pen.finish().unwrap();
    let before = stroke.bounds();
    assert_eq!(stroke.samples()[0].tilt, Some(TILT));
    stroke.correct(1, Some(1.), Some(TILT)).unwrap();
    assert_eq!(stroke.samples()[1].pressure, Some(1.));
    assert_eq!(stroke.samples()[1].position, second.position);
    assert_eq!(stroke.samples()[1].elapsed, second.elapsed);
    assert_eq!(stroke.bounds(), before);
    assert!(stroke.correct(1, Some(f64::NAN), None).is_err());
    assert_eq!(stroke.samples()[1].pressure, Some(1.));
    assert_eq!(stroke.samples()[1].tilt, Some(TILT));
}

#[test]
fn invalid_batches_keep_previous_measurements_and_transient_tail_intact() {
    let mut pen = StrokeBuilder::default();
    let first = sample(0., 20);
    let prediction = sample(0.1, 25);
    pen.extend(&[first], &[prediction]).unwrap();
    let next = sample(0.2, 21);
    for (bad, error) in [
        (sample(f64::INFINITY, 24), InkError::InvalidPosition),
        (sample(f64::NAN, 24), InkError::InvalidPosition),
        (sample(1., 19), InkError::OutOfOrder),
        (
            Sample {
                pressure: Some(1.01),
                ..next
            },
            InkError::InvalidPressure,
        ),
        (
            Sample {
                pressure: Some(-0.2),
                ..next
            },
            InkError::InvalidPressure,
        ),
        (
            Sample {
                pressure: Some(f64::NAN),
                ..next
            },
            InkError::InvalidPressure,
        ),
        (
            Sample {
                tilt: Some(Tilt {
                    altitude: 2.,
                    ..TILT
                }),
                ..next
            },
            InkError::InvalidTilt,
        ),
        (
            Sample {
                tilt: Some(Tilt {
                    azimuth: f64::NAN,
                    ..TILT
                }),
                ..next
            },
            InkError::InvalidTilt,
        ),
    ] {
        assert_eq!(pen.extend(&[next, bad], &[]), Err(error));
        assert_eq!(pen.extend(&[next], &[bad]), Err(error));
        assert_eq!(pen.measured(), [first]);
        assert_eq!(pen.predicted(), [prediction]);
    }
    pen.extend(&[], &[]).unwrap();
    assert!(pen.predicted().is_empty());
    assert_eq!(pen.finish().unwrap().samples(), [first]);
}

#[test]
fn taps_repeated_points_and_cancelled_contacts_do_not_fabricate_segments() {
    let dot = sample(35.25, 0);
    let mut prediction_only = StrokeBuilder::default();
    prediction_only.extend(&[], &[dot]).unwrap();
    assert!(prediction_only.finish().is_none());
    assert!(StrokeBuilder::default().finish().is_none());
    let mut cancelled = StrokeBuilder::default();
    cancelled.extend(&[sample(-1., 0)], &[]).unwrap();
    drop(cancelled);
    for points in [&[dot][..], &[dot, dot]] {
        let mut pen = StrokeBuilder::default();
        pen.extend(points, &[]).unwrap();
        let stroke = pen.finish().unwrap();
        assert_eq!(stroke.samples(), points);
        assert!(stroke.hit_test(dot.position, 0.));
        assert!(stroke.hit_test(dot.position + pt(0.25, 0.), 0.25));
        assert!(!stroke.hit_test(dot.position + pt(0.25, 0.25), 0.25));
        assert!(!stroke.hit_test(dot.position, -1.));
        assert!(!stroke.hit_test(dot.position, f64::INFINITY));
    }
}

#[test]
fn camera_changes_do_not_snap_or_reproject_existing_ink() {
    let mut camera = Camera {
        center: pt(-40.25, 105.5),
        zoom: 2.,
        size: pt(1024., 768.),
    };
    let mut pen = StrokeBuilder::default();
    let start = camera.world(pt(512.25, 384.75));
    assert_eq!(start, pt(-40.125, 105.875));
    pen.extend(&[Sample::new(start, Duration::ZERO)], &[])
        .unwrap();
    camera.zoom_at(pt(300., 320.), 2.);
    camera.center = camera.center + pt(12.125, -2.);
    let end = start + pt(20., 0.);
    let captured = camera.world(camera.screen(end));
    pen.extend(&[Sample::new(captured, Duration::from_micros(4_167))], &[])
        .unwrap();
    let stroke = pen.finish().unwrap();
    assert_eq!(stroke.samples()[0].position, start);
    assert_eq!(stroke.samples()[1].position, end);
    assert_eq!(stroke.samples()[1].elapsed.as_micros(), 4_167);
    let mid = (start + end) / 2.;
    assert!(stroke.hit_test(mid + pt(0., 0.25), 1. / camera.zoom));
    assert!(!stroke.hit_test(mid + pt(0., 0.375), 1. / camera.zoom));
}

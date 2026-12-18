//! Kernel guard, real-shape streaming timing and interruption regressions.
use super::*;
use std::{collections::BTreeSet, sync::atomic::Ordering};

fn points(rows: usize, columns: usize) -> Dense {
    let mut data = Dense {
        rows,
        columns,
        values: vec![0.0; rows * columns],
    };
    for row in 0..rows {
        data.values[row * columns + (row / (rows / 4)) % 4] = 1.0;
    }
    data
}

#[test]
fn insights_density_streams_real_384d_shape_under_aggregate_memory_bound() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let data = points(512, 384);
    work.max_bytes = 3 * 1024 * 1024;
    assert!(data.rows * data.rows * 8 + data.values.capacity() * 8 > work.max_bytes);
    let start = Instant::now();
    let fit = fit(&data, 16, 5, &work).unwrap();
    eprintln!(
        "density512x384 elapsed={:?}, admitted={} bytes",
        start.elapsed(),
        work.max_bytes
    );
    assert!(fit.labels.iter().all(Option::is_some));
    assert_eq!(fit.labels.iter().copied().collect::<BTreeSet<_>>().len(), 4);
}

#[test]
fn insights_density_rejects_bad_dimensions_nonfinite_overflow_and_retained_capacity() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut data = points(4, 4);
    data.values[0] = f64::NAN;
    assert!(matches!(fit(&data, 2, 1, &work), Err(Error::Invalid(_))));
    data.values[0] = f64::INFINITY;
    assert!(matches!(fit(&data, 2, 1, &work), Err(Error::Invalid(_))));
    data.values[0] = f64::MAX;
    data.values[4] = -f64::MAX;
    assert!(matches!(
        fit(&data, 2, 1, &work),
        Err(Error::Invalid("Euclidean density distance overflow"))
    ));
    data.columns = 5;
    assert!(matches!(fit(&data, 2, 1, &work), Err(Error::Invalid(_))));
    let mut data = points(4, 4);
    data.values.reserve(1_000_000);
    let mut bounded = work;
    bounded.max_bytes = 1024 * 1024;
    assert!(matches!(fit(&data, 2, 1, &bounded), Err(Error::Budget)));
}

#[test]
fn insights_density_obeys_live_cancel_and_deadline_without_partial_noise_result() {
    let signal = AtomicBool::new(false);
    let data = points(4096, 384);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(10));
            signal.store(true, Ordering::Relaxed);
        });
        assert!(matches!(
            fit(&data, 5, 3, &work(&signal)),
            Err(Error::Cancelled)
        ));
    });
    signal.store(false, Ordering::Relaxed);
    let mut deadline = work(&signal);
    deadline.deadline = Instant::now() + Duration::from_millis(5);
    assert!(matches!(fit(&data, 5, 3, &deadline), Err(Error::Deadline)));
}

#[test]
fn insights_density_condenses_deep_hierarchy_iteratively() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let count = 20_000;
    let hierarchy: Vec<_> = (0..count - 1)
        .map(|row| tree::Join {
            left: if row == 0 { 0 } else { count + row - 1 },
            right: row + 1,
            distance: 1.0,
            size: row + 2,
        })
        .collect();
    let condensed = tree::condense(&hierarchy, count, 2, &work).unwrap();
    assert_eq!(condensed.len(), count);
    assert!(
        select::labels(&condensed, count, &work)
            .unwrap()
            .iter()
            .all(Option::is_none)
    );
}

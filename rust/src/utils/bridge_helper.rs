use flutter_rust_bridge::{frb, DartFnFuture};
use futures::{Stream, StreamExt};
use rx_rust::observable::{
    stream::{Bounded, Latest, ObservableTryStream, StreamBuffer},
    ObservableExt, ObservableTypes,
};
use std::{fmt::Debug, num::NonZeroUsize};
use tokio::task::JoinHandle;

/// Keeps a bridged subscription alive: dropping it on the Dart side cancels the pump task, which
/// drops the stream and so disposes the underlying rx-rust subscription.
#[frb(opaque)]
pub struct BridgeSubscription {
    task: JoinHandle<()>,
}

impl Drop for BridgeSubscription {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Forwards a stream of states to the Dart callbacks: values that arrive while Dart is still busy
/// with an earlier one collapse into the newest, since Dart only needs the current state.
///
/// Use it for anything Dart renders as "what it is now", such as a setting, a mode or a looked up
/// text; a stream whose every value counts goes through [`bridge_event_stream`] instead.
///
/// The observable's error `E` is converted into the error `BE` that `on_termination` takes, so an
/// `Infallible` observable reaches a Dart callback typed with
/// [`BridgeNever`](crate::utils::never::BridgeNever) without `with_error_type` at the call site.
pub(crate) fn bridge_state_stream<OE, T, E, BE>(
    observable: OE,
    on_next: impl Fn(T) -> DartFnFuture<()> + Send + 'static,
    on_termination: impl FnOnce(Option<BE>) -> DartFnFuture<()> + Send + 'static,
) -> BridgeSubscription
where
    OE: ObservableTypes<Item = T, Error = E> + Send + 'static,
    ObservableTryStream<T, E, OE, Latest<T>>: Stream<Item = Result<T, E>> + Send,
    T: Send + 'static,
    E: Into<BE> + Debug + Send + 'static,
    BE: Send + 'static,
{
    pump(observable, Latest::new(), on_next, on_termination)
}

/// Forwards a stream of events to the Dart callbacks, in order: each one counts, so none is
/// skipped while Dart keeps up.
///
/// At most `capacity` events wait for Dart. A source faster than that is a problem to fix at the
/// source, but it must not take the process down with it, so beyond that the oldest waiting
/// events are dropped and a warning saying how many is logged before the next one is forwarded.
///
/// See [`bridge_state_stream`] for the error conversion.
pub(crate) fn bridge_event_stream<OE, T, E, BE>(
    observable: OE,
    capacity: NonZeroUsize,
    on_next: impl Fn(T) -> DartFnFuture<()> + Send + 'static,
    on_termination: impl FnOnce(Option<BE>) -> DartFnFuture<()> + Send + 'static,
) -> BridgeSubscription
where
    OE: ObservableTypes<Item = T, Error = E> + Send + 'static,
    ObservableTryStream<T, E, OE, CountingDrops<T>>: Stream<Item = Result<(usize, T), E>> + Send,
    T: Send + 'static,
    E: Into<BE> + Debug + Send + 'static,
    BE: Send + 'static,
{
    pump(
        observable,
        CountingDrops::new(capacity),
        move |(dropped, value)| {
            // Logged here, in the pump task, and not where the event is dropped: that runs under
            // the buffer's lock, and for the log stream a log call there would come right back
            // into the same buffer.
            if dropped > 0 {
                log::warn!("Bridge dropped {dropped} events: Dart fell behind the source");
            }
            on_next(value)
        },
        on_termination,
    )
}

/// Subscribes to `observable` and forwards what `buffer` yields to the Dart callbacks.
///
/// The observable is taken by its own type, not type-erased, so a pipeline built at a call site
/// reaches the bridge without a box; the bound asks exactly what pumping it as a stream needs,
/// which is that the stream it becomes is a `Send` [`Stream`] the Tokio task can own.
///
/// That stream is pumped by a single Tokio task, which awaits `on_item` for every item before
/// pulling the next one. That keeps the Dart callbacks ordered and gives the pipeline its back
/// pressure: values arriving while Dart is busy wait in `buffer` instead of overlapping calls, and
/// the buffer decides what a source faster than Dart costs.
fn pump<OE, T, E, BE, B>(
    observable: OE,
    buffer: B,
    on_item: impl Fn(B::Item) -> DartFnFuture<()> + Send + 'static,
    on_termination: impl FnOnce(Option<BE>) -> DartFnFuture<()> + Send + 'static,
) -> BridgeSubscription
where
    OE: ObservableTypes<Item = T, Error = E> + Send + 'static,
    B: StreamBuffer<T> + Send + 'static,
    B::Item: Send,
    ObservableTryStream<T, E, OE, B>: Stream<Item = Result<B::Item, E>> + Send,
    E: Into<BE> + Debug + Send + 'static,
    BE: Send + 'static,
{
    let task = tokio::spawn(async move {
        let mut stream = observable.into_try_stream_with_buffer(buffer);
        let mut error: Option<E> = None;
        while let Some(event) = stream.next().await {
            match event {
                Ok(item) => on_item(item).await,
                Err(err) => {
                    error = Some(err);
                    break;
                }
            }
        }
        if let Some(error) = &error {
            log::error!("Bridge on_termination error: {:?}", error);
        }
        on_termination(error.map(Into::into)).await;
    });
    BridgeSubscription { task }
}

/// A [`Bounded`] buffer that drops the oldest events beyond its capacity and counts them, so that
/// a drop is reported rather than silent: each event it yields carries how many were dropped
/// since the one before it.
pub(crate) struct CountingDrops<T> {
    events: Bounded<T>,
    dropped: usize,
}

impl<T> CountingDrops<T> {
    fn new(capacity: NonZeroUsize) -> Self {
        Self {
            events: Bounded::drop_oldest(capacity),
            dropped: 0,
        }
    }
}

impl<T> StreamBuffer<T> for CountingDrops<T> {
    type Item = (usize, T);

    fn push(&mut self, item: T) -> Option<T> {
        let evicted = self.events.push(item);
        if evicted.is_some() {
            self.dropped = self.dropped.saturating_add(1);
        }
        evicted
    }

    fn pop(&mut self) -> Option<(usize, T)> {
        self.events
            .pop()
            .map(|event| (std::mem::take(&mut self.dropped), event))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rx_rust::{
        observer::{Observer, Termination},
        subject::{behavior_subject::BehaviorSubject, publish_subject::PublishSubject},
        thread_mode::Shared,
    };
    use std::{
        convert::Infallible,
        sync::{Arc, Mutex},
    };
    use tokio::sync::{mpsc, oneshot, Notify};

    type Subject = BehaviorSubject<'static, u8, Infallible, Shared>;
    type OnNext = Box<dyn Fn(u8) -> DartFnFuture<()> + Send>;
    type OnTermination = Box<dyn FnOnce(Option<Infallible>) -> DartFnFuture<()> + Send>;

    /// Bridges a behavior subject starting at 0 with `bridge`, holding Dart's first `on_next`
    /// until `pushed` has been pushed, and returns every value Dart saw once the subject
    /// completes.
    async fn values_seen_by_a_busy_dart(
        bridge: impl FnOnce(Subject, OnNext, OnTermination) -> BridgeSubscription,
        pushed: &[u8],
    ) -> Vec<u8> {
        let mut subject: Subject = BehaviorSubject::shared(0);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let release = Arc::new(Notify::new());
        let (entered_tx, mut entered_rx) = mpsc::unbounded_channel();
        let (done_tx, done_rx) = oneshot::channel();

        let on_next: OnNext = {
            let seen = seen.clone();
            let release = release.clone();
            Box::new(move |value| {
                let seen = seen.clone();
                let release = release.clone();
                let entered_tx = entered_tx.clone();
                Box::pin(async move {
                    seen.lock().unwrap().push(value);
                    let _ = entered_tx.send(value);
                    if value == 0 {
                        release.notified().await;
                    }
                })
            })
        };
        let on_termination: OnTermination = Box::new(move |_| {
            Box::pin(async move {
                let _ = done_tx.send(());
            })
        });
        let _subscription = bridge(subject.clone(), on_next, on_termination);

        // Dart is now busy with the first value.
        assert_eq!(entered_rx.recv().await, Some(0));
        for value in pushed {
            assert!(subject.on_next(*value).is_continue());
        }
        subject.on_termination(Termination::Completed);
        release.notify_one();
        done_rx.await.unwrap();

        let seen = seen.lock().unwrap().clone();
        seen
    }

    /// Dart only needs the current state: what arrives while it is busy collapses into the
    /// newest value.
    #[tokio::test]
    async fn a_state_stream_hands_dart_only_the_newest_value() {
        let seen = values_seen_by_a_busy_dart(
            |subject, on_next, on_termination| {
                bridge_state_stream(subject, on_next, on_termination)
            },
            &[1, 2, 3],
        )
        .await;
        assert_eq!(seen, [0, 3]);
    }

    /// An event stream keeps what it can hold, in order, and drops the oldest beyond that instead
    /// of growing without limit.
    #[tokio::test]
    async fn an_event_stream_drops_the_oldest_events_beyond_its_capacity() {
        let seen = values_seen_by_a_busy_dart(
            |subject, on_next, on_termination| {
                bridge_event_stream(
                    subject,
                    NonZeroUsize::new(2).unwrap(),
                    on_next,
                    on_termination,
                )
            },
            &[1, 2, 3, 4],
        )
        .await;
        assert_eq!(seen, [0, 3, 4]);
    }

    /// The drops are counted and handed out with the next event, once, so the bridge can report
    /// them.
    #[test]
    fn dropped_events_are_counted_with_the_next_one() {
        let mut buffer = CountingDrops::new(NonZeroUsize::new(2).unwrap());
        for event in 1..=4 {
            buffer.push(event);
        }
        assert_eq!(buffer.pop(), Some((2, 3)));
        assert_eq!(buffer.pop(), Some((0, 4)));
        assert_eq!(buffer.pop(), None);
    }

    /// An error terminates the pumped stream with that error, which is what the bridge forwards
    /// to Dart as a failed termination.
    #[tokio::test]
    async fn an_error_reaches_on_termination() {
        let mut subject: PublishSubject<'static, u8, String, Shared> = PublishSubject::shared();
        let (entered_tx, mut entered_rx) = mpsc::unbounded_channel();
        let (done_tx, done_rx) = oneshot::channel();

        // A publish subject drops what it cannot deliver, so the first value is pushed until the
        // bridge has subscribed and Dart has seen it.
        let _subscription = bridge_state_stream(
            subject.clone(),
            move |value: u8| -> DartFnFuture<()> {
                let _ = entered_tx.send(value);
                Box::pin(async {})
            },
            move |error: Option<String>| -> DartFnFuture<()> {
                let _ = done_tx.send(error);
                Box::pin(async {})
            },
        );
        while entered_rx.try_recv().is_err() {
            assert!(subject.on_next(7).is_continue());
            tokio::task::yield_now().await;
        }

        subject.on_termination(Termination::Error("boom".to_owned()));
        assert_eq!(done_rx.await.unwrap().as_deref(), Some("boom"));
    }
}

//! Turns a source's pictures into a stream of sampled frames for analysis.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};

use crate::{CaptureError, Frame};

/// Analysis runs at 5 to 10 frames a second; full rate is not needed.
pub const DEFAULT_FPS: f32 = 8.;

/// Picks which pictures to keep so the stream runs at a fixed rate.
#[derive(Clone, Debug)]
pub struct Sampler {
    interval: Duration,
    next: Option<Duration>,
}

impl Sampler {
    pub fn new(fps: f32) -> Self {
        Self {
            interval: Duration::from_nanos((1e9 / fps.max(0.1) as f64).round() as u64),
            next: None,
        }
    }

    /// Keeps every picture.
    pub fn all() -> Self {
        Self {
            interval: Duration::ZERO,
            next: None,
        }
    }

    /// Whether the picture at `time` should be kept.
    pub fn wants(&mut self, time: Duration) -> bool {
        match self.next {
            Some(next) if time < next => false,
            Some(next) => {
                // Step from the planned time so the rate doesn't drift, but
                // catch up rather than burst after a gap.
                let mut n = next + self.interval;
                if n <= time {
                    n = time + self.interval;
                }
                self.next = Some(n);
                true
            }
            None => {
                self.next = Some(time + self.interval);
                true
            }
        }
    }
}

/// What a running source reports.
#[derive(Debug)]
pub enum SourceEvent {
    Frame(Frame),
    /// Window capture on Wayland: a token that lets the next session reuse
    /// the user's window choice without asking again. Save it in settings.
    RestoreToken(String),
    /// The source finished (end of file, or the device went away cleanly).
    Ended,
    Failed(CaptureError),
}

/// How a source hands frames to a consumer that is slower than it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Live sources: drop frames rather than fall behind.
    DropWhenBusy,
    /// Files processed for testing: never drop, wait for the consumer.
    Wait,
}

/// The receiving end of a running source. Dropping it stops the source.
pub struct FrameStream {
    rx: mpsc::Receiver<SourceEvent>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// The sending end, held by a source's thread.
#[derive(Clone)]
pub struct FrameSink {
    tx: mpsc::SyncSender<SourceEvent>,
    stop: Arc<AtomicBool>,
    delivery: Delivery,
}

impl FrameSink {
    /// Hands over a frame. Returns false once the stream has been stopped.
    pub fn send(&self, frame: Frame) -> bool {
        if self.stopped() {
            return false;
        }
        match self.delivery {
            Delivery::Wait => self.tx.send(SourceEvent::Frame(frame)).is_ok(),
            Delivery::DropWhenBusy => match self.tx.try_send(SourceEvent::Frame(frame)) {
                Ok(()) | Err(mpsc::TrySendError::Full(_)) => true,
                Err(mpsc::TrySendError::Disconnected(_)) => false,
            },
        }
    }

    /// Passes on a window capture restore token.
    pub fn restore_token(&self, token: String) {
        let _ = self.tx.send(SourceEvent::RestoreToken(token));
    }

    pub fn end(&self, result: Result<(), CaptureError>) {
        let _ = self.tx.send(match result {
            Ok(()) => SourceEvent::Ended,
            Err(e) => SourceEvent::Failed(e),
        });
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

impl FrameStream {
    /// Runs `body` on its own thread with a sink to send frames into.
    pub fn spawn(
        name: &str,
        delivery: Delivery,
        body: impl FnOnce(&FrameSink) -> Result<(), CaptureError> + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel(2);
        let stop = Arc::new(AtomicBool::new(false));
        let sink = FrameSink {
            tx,
            stop: stop.clone(),
            delivery,
        };
        let thread = std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || {
                let result = body(&sink);
                sink.end(result);
            })
            .expect("could not start a capture thread");
        Self {
            rx,
            stop,
            thread: Some(thread),
        }
    }

    /// Waits for the next event. `None` once the source has finished and
    /// everything was read.
    pub fn recv(&self) -> Option<SourceEvent> {
        self.rx.recv().ok()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Option<SourceEvent> {
        self.rx.recv_timeout(timeout).ok()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Iterator for FrameStream {
    type Item = SourceEvent;

    fn next(&mut self) -> Option<SourceEvent> {
        self.recv()
    }
}

impl Drop for FrameStream {
    fn drop(&mut self) {
        self.stop();
        // Unblock a sender waiting on a full channel.
        while self.rx.try_recv().is_ok() {}
        if let Some(t) = self.thread.take() {
            drop(std::mem::replace(&mut self.rx, mpsc::sync_channel(0).1));
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn sampler_keeps_the_target_rate() {
        let mut s = Sampler::new(10.);
        let kept: Vec<u64> = (0..60)
            .map(|i| i * 33)
            .filter(|t| s.wants(ms(*t)))
            .collect();
        // 2 s of 30 fps footage at 10 fps.
        assert!((19..=21).contains(&kept.len()), "{}", kept.len());
        assert_eq!(kept[0], 0);
    }

    #[test]
    fn sampler_catches_up_after_a_gap() {
        let mut s = Sampler::new(10.);
        assert!(s.wants(ms(0)));
        assert!(s.wants(ms(5000)));
        assert!(!s.wants(ms(5050)));
        assert!(s.wants(ms(5100)));
    }

    #[test]
    fn sampler_all_keeps_everything() {
        let mut s = Sampler::all();
        assert!((0..10).all(|i| s.wants(ms(i))));
    }

    #[test]
    fn dropping_the_stream_stops_the_source() {
        let stream = FrameStream::spawn("test", Delivery::Wait, |sink| {
            let frame = Frame {
                width: 1,
                height: 1,
                rgb: vec![0; 3].into(),
                time: Duration::ZERO,
                index: 0,
            };
            while sink.send(frame.clone()) {}
            Ok(())
        });
        assert!(matches!(stream.recv(), Some(SourceEvent::Frame(_))));
        drop(stream);
    }
}

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

/// Lock-free Single-Producer Single-Consumer (SPSC) audio ring buffer.
/// Pre-allocates a power-of-two buffer so real-time audio callbacks perform zero heap allocations.
pub struct SpscRingBuffer {
    buf: Box<[UnsafeCell<f32>]>,
    mask: usize,
    read_pos: AtomicUsize,
    write_pos: AtomicUsize,
    underruns: AtomicU64,
    overruns: AtomicU64,
}

// SAFETY: SPSC protocol guarantees only the producer writes to [write_pos..] and
// only the consumer reads from [read_pos..], synchronized via Acquire/Release atomics.
unsafe impl Send for SpscRingBuffer {}
unsafe impl Sync for SpscRingBuffer {}

pub struct RingProducer {
    inner: Arc<SpscRingBuffer>,
}

pub struct RingConsumer {
    inner: Arc<SpscRingBuffer>,
}

impl SpscRingBuffer {
    /// Creates a matched producer/consumer pair with capacity rounded up to a power of two.
    pub fn new(min_capacity_samples: usize) -> (RingProducer, RingConsumer) {
        let cap = min_capacity_samples.max(256).next_power_of_two();
        let mut vec = Vec::with_capacity(cap);
        for _ in 0..cap {
            vec.push(UnsafeCell::new(0.0));
        }
        let inner = Arc::new(Self {
            buf: vec.into_boxed_slice(),
            mask: cap - 1,
            read_pos: AtomicUsize::new(0),
            write_pos: AtomicUsize::new(0),
            underruns: AtomicU64::new(0),
            overruns: AtomicU64::new(0),
        });
        (
            RingProducer { inner: Arc::clone(&inner) },
            RingConsumer { inner },
        )
    }

    #[inline]
    pub fn capacity(&self) -> usize {
        self.mask + 1
    }

    #[inline]
    pub fn available_read(&self) -> usize {
        let w = self.write_pos.load(Ordering::Acquire);
        let r = self.read_pos.load(Ordering::Relaxed);
        w.wrapping_sub(r)
    }

    #[inline]
    pub fn available_write(&self) -> usize {
        self.capacity() - self.available_read()
    }

    #[inline]
    pub fn underrun_count(&self) -> u64 {
        self.underruns.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn overrun_count(&self) -> u64 {
        self.overruns.load(Ordering::Relaxed)
    }
}

impl RingProducer {
    /// Pushes as many samples as fit without blocking or allocating.
    /// Increments the overrun counter if samples had to be dropped.
    #[inline]
    pub fn push_slice(&self, input: &[f32]) -> usize {
        let w = self.inner.write_pos.load(Ordering::Relaxed);
        let r = self.inner.read_pos.load(Ordering::Acquire);
        let cap = self.inner.capacity();
        let free = cap.saturating_sub(w.wrapping_sub(r));
        let to_write = input.len().min(free);
        if to_write < input.len() {
            self.inner.overruns.fetch_add(1, Ordering::Relaxed);
        }
        let mask = self.inner.mask;
        for (i, &sample) in input.iter().take(to_write).enumerate() {
            unsafe {
                *self.inner.buf[(w.wrapping_add(i)) & mask].get() = sample;
            }
        }
        self.inner.write_pos.store(w.wrapping_add(to_write), Ordering::Release);
        to_write
    }

    #[inline]
    pub fn available_read(&self) -> usize {
        self.inner.available_read()
    }

    #[inline]
    pub fn overrun_count(&self) -> u64 {
        self.inner.overrun_count()
    }

    #[inline]
    pub fn underrun_count(&self) -> u64 {
        self.inner.underrun_count()
    }
}

impl RingConsumer {
    /// Pops samples into `output`, zero-filling any remainder on underrun.
    /// Returns the number of real samples read.
    #[inline]
    pub fn pop_slice(&self, output: &mut [f32]) -> usize {
        let r = self.inner.read_pos.load(Ordering::Relaxed);
        let w = self.inner.write_pos.load(Ordering::Acquire);
        let avail = w.wrapping_sub(r);
        let to_read = output.len().min(avail);
        let mask = self.inner.mask;
        for (i, slot) in output.iter_mut().take(to_read).enumerate() {
            unsafe {
                *slot = *self.inner.buf[(r.wrapping_add(i)) & mask].get();
            }
        }
        if to_read < output.len() {
            self.inner.underruns.fetch_add(1, Ordering::Relaxed);
            for slot in output.iter_mut().skip(to_read) {
                *slot = 0.0;
            }
        }
        self.inner.read_pos.store(r.wrapping_add(to_read), Ordering::Release);
        to_read
    }

    #[inline]
    pub fn available_read(&self) -> usize {
        self.inner.available_read()
    }

    #[inline]
    pub fn underrun_count(&self) -> u64 {
        self.inner.underrun_count()
    }

    #[inline]
    pub fn overrun_count(&self) -> u64 {
        self.inner.overrun_count()
    }
}

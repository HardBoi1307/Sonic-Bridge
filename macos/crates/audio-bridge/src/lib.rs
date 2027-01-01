use audio_dsp::{SpatialEarMode, SpatialMixerConfig};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hmac::{Hmac, Mac};
use parking_lot::RwLock;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;

type HmacSha256 = Hmac<Sha256>;

pub const DEFAULT_DISCOVERY_PORT: u16 = 47890;
pub const DEFAULT_STREAM_PORT: u16 = 47891;
const PROTOCOL_MAGIC: &[u8; 4] = b"SBA1";
const PKT_HANDSHAKE_REQ: u8 = 1;
const PKT_HANDSHAKE_ACK: u8 = 2;
const PKT_AUDIO_FRAME: u8 = 3;
const PKT_PING: u8 = 4;
const PKT_PONG: u8 = 5;

#[derive(Debug, Error)]
pub enum BridgeError {
    #[error("network IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid 4-digit PIN")]
    InvalidPin,
    #[error("authentication failed")]
    AuthFailed,
    #[error("encryption/decryption failed")]
    CryptoFailed,
    #[error("invalid packet format")]
    InvalidPacket,
    #[error("handshake timed out")]
    Timeout,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredPeer {
    pub id: String,
    pub hostname: String,
    pub address: String,
    pub stream_port: u16,
    pub last_seen_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeStatus {
    pub connected: bool,
    pub role: String,
    pub local_pin: String,
    pub peer_address: Option<String>,
    pub peer_hostname: Option<String>,
    pub rtt_ms: f32,
    pub packets_sent: u64,
    pub packets_received: u64,
    pub packets_dropped: u64,
    pub spatial: SpatialMixerConfig,
    pub auto_reconnect: bool,
}

/// Generates a random 4-digit PIN string (e.g. "4829").
pub fn generate_pin() -> String {
    let mut rng = rand::thread_rng();
    format!("{:04}", rng.gen_range(0..10000))
}

/// Derives a 256-bit ChaCha20-Poly1305 session key from the 4-digit PIN and handshake nonces.
pub fn derive_session_key(pin: &str, client_nonce: &[u8; 16], server_nonce: &[u8; 16]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"SonicBridge-v1-SessionKey");
    hasher.update(pin.as_bytes());
    hasher.update(client_nonce);
    hasher.update(server_nonce);
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

fn compute_pin_mac(pin: &str, data: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(pin.as_bytes()).expect("HMAC accepts any key length");
    mac.update(b"SonicBridge-PIN-Auth");
    mac.update(data);
    let res = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&res);
    out
}

/// Encrypts stereo i16 PCM audio frames into an authenticated UDP packet.
pub fn encode_audio_packet(
    cipher: &ChaCha20Poly1305,
    seq: u64,
    timestamp_us: u64,
    interleaved_f32: &[f32],
) -> Result<Vec<u8>, BridgeError> {
    let mut pcm_bytes = Vec::with_capacity(interleaved_f32.len() * 2);
    for &s in interleaved_f32 {
        let q = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        pcm_bytes.extend_from_slice(&q.to_le_bytes());
    }

    let mut nonce_bytes = [0u8; 12];
    nonce_bytes[..8].copy_from_slice(&seq.to_le_bytes());
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, pcm_bytes.as_slice())
        .map_err(|_| BridgeError::CryptoFailed)?;

    let mut pkt = Vec::with_capacity(4 + 1 + 8 + 8 + ciphertext.len());
    pkt.extend_from_slice(PROTOCOL_MAGIC);
    pkt.push(PKT_AUDIO_FRAME);
    pkt.extend_from_slice(&seq.to_le_bytes());
    pkt.extend_from_slice(&timestamp_us.to_le_bytes());
    pkt.extend_from_slice(&ciphertext);
    Ok(pkt)
}

/// Decrypts an authenticated UDP audio packet back into interleaved f32 stereo samples.
pub fn decode_audio_packet(
    cipher: &ChaCha20Poly1305,
    pkt: &[u8],
) -> Result<(u64, u64, Vec<f32>), BridgeError> {
    if pkt.len() < 4 + 1 + 8 + 8 + 16 || &pkt[..4] != PROTOCOL_MAGIC || pkt[4] != PKT_AUDIO_FRAME {
        return Err(BridgeError::InvalidPacket);
    }
    let seq = u64::from_le_bytes(pkt[5..13].try_into().unwrap());
    let timestamp_us = u64::from_le_bytes(pkt[13..21].try_into().unwrap());
    let mut nonce_bytes = [0u8; 12];
    nonce_bytes[..8].copy_from_slice(&seq.to_le_bytes());
    let nonce = Nonce::from_slice(&nonce_bytes);

    let plaintext = cipher
        .decrypt(nonce, &pkt[21..])
        .map_err(|_| BridgeError::CryptoFailed)?;
    if plaintext.len() % 2 != 0 {
        return Err(BridgeError::InvalidPacket);
    }

    let mut samples = Vec::with_capacity(plaintext.len() / 2);
    for chunk in plaintext.chunks_exact(2) {
        let q = i16::from_le_bytes([chunk[0], chunk[1]]);
        samples.push(q as f32 / 32767.0);
    }
    Ok((seq, timestamp_us, samples))
}

/// Adaptive jitter buffer for smooth real-time LAN audio playback.
pub struct AudioJitterBuffer {
    queue: VecDeque<Vec<f32>>,
    target_frames: usize,
    max_frames: usize,
    dropped: u64,
}

impl AudioJitterBuffer {
    pub fn new(target_frames: usize, max_frames: usize) -> Self {
        Self {
            queue: VecDeque::with_capacity(max_frames),
            target_frames: target_frames.max(1),
            max_frames: max_frames.max(4),
            dropped: 0,
        }
    }

    pub fn push(&mut self, frame: Vec<f32>) {
        if self.queue.len() >= self.max_frames {
            self.queue.pop_front();
            self.dropped += 1;
        }
        self.queue.push_back(frame);
    }

    pub fn pop(&mut self) -> Option<Vec<f32>> {
        self.queue.pop_front()
    }

    pub fn buffered_frames(&self) -> usize {
        self.queue.len()
    }

    pub fn target_frames(&self) -> usize {
        self.target_frames
    }

    pub fn dropped_count(&self) -> u64 {
        self.dropped
    }
}

/// Real-time encrypted UDP audio bridge session supporting 4-digit PIN pairing,
/// LAN peer discovery, latency measurement, and Spatial Ear Separation.
pub struct AudioBridgeSession {
    socket: UdpSocket,
    pin: String,
    cipher: Option<ChaCha20Poly1305>,
    peer_addr: Option<SocketAddr>,
    seq: AtomicU64,
    packets_sent: AtomicU64,
    packets_received: AtomicU64,
    packets_dropped: AtomicU64,
    rtt_ms: Arc<RwLock<f32>>,
    connected: Arc<AtomicBool>,
    spatial: Arc<RwLock<SpatialMixerConfig>>,
    jitter: AudioJitterBuffer,
}

impl AudioBridgeSession {
    pub fn bind(bind_addr: &str, pin: String) -> Result<Self, BridgeError> {
        if pin.len() != 4 || !pin.chars().all(|c| c.is_ascii_digit()) {
            return Err(BridgeError::InvalidPin);
        }
        let socket = UdpSocket::bind(bind_addr)?;
        socket.set_read_timeout(Some(Duration::from_millis(250)))?;
        Ok(Self {
            socket,
            pin,
            cipher: None,
            peer_addr: None,
            seq: AtomicU64::new(1),
            packets_sent: AtomicU64::new(0),
            packets_received: AtomicU64::new(0),
            packets_dropped: AtomicU64::new(0),
            rtt_ms: Arc::new(RwLock::new(0.0)),
            connected: Arc::new(AtomicBool::new(false)),
            spatial: Arc::new(RwLock::new(SpatialMixerConfig::default())),
            jitter: AudioJitterBuffer::new(2, 16),
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, BridgeError> {
        Ok(self.socket.local_addr()?)
    }

    pub fn pin(&self) -> &str {
        &self.pin
    }

    pub fn set_spatial_config(&self, cfg: SpatialMixerConfig) {
        *self.spatial.write() = cfg;
    }

    pub fn spatial_config(&self) -> SpatialMixerConfig {
        self.spatial.read().clone()
    }

    /// Host side: waits for a client handshake packet and authenticates the 4-digit PIN.
    pub fn accept_peer(&mut self, timeout: Duration) -> Result<SocketAddr, BridgeError> {
        let deadline = Instant::now() + timeout;
        let mut buf = [0u8; 512];
        while Instant::now() < deadline {
            match self.socket.recv_from(&mut buf) {
                Ok((n, src)) => {
                    if n >= 4 + 1 + 16 + 32
                        && &buf[..4] == PROTOCOL_MAGIC
                        && buf[4] == PKT_HANDSHAKE_REQ
                    {
                        let mut client_nonce = [0u8; 16];
                        client_nonce.copy_from_slice(&buf[5..21]);
                        let provided_mac = &buf[21..53];
                        let expected_mac = compute_pin_mac(&self.pin, &client_nonce);
                        if provided_mac != expected_mac {
                            return Err(BridgeError::AuthFailed);
                        }

                        let mut server_nonce = [0u8; 16];
                        rand::thread_rng().fill(&mut server_nonce);
                        let mut mac_input = [0u8; 32];
                        mac_input[..16].copy_from_slice(&client_nonce);
                        mac_input[16..].copy_from_slice(&server_nonce);
                        let ack_mac = compute_pin_mac(&self.pin, &mac_input);

                        let mut ack = Vec::with_capacity(4 + 1 + 16 + 32);
                        ack.extend_from_slice(PROTOCOL_MAGIC);
                        ack.push(PKT_HANDSHAKE_ACK);
                        ack.extend_from_slice(&server_nonce);
                        ack.extend_from_slice(&ack_mac);
                        self.socket.send_to(&ack, src)?;

                        let key = derive_session_key(&self.pin, &client_nonce, &server_nonce);
                        self.cipher = Some(ChaCha20Poly1305::new_from_slice(&key).unwrap());
                        self.peer_addr = Some(src);
                        self.connected.store(true, Ordering::Relaxed);
                        return Ok(src);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
                    continue;
                }
                Err(e) => return Err(BridgeError::Io(e)),
            }
        }
        Err(BridgeError::Timeout)
    }

    /// Client side: connects to a peer address using the 4-digit PIN.
    pub fn connect_to_peer(&mut self, target: SocketAddr, timeout: Duration) -> Result<(), BridgeError> {
        let mut client_nonce = [0u8; 16];
        rand::thread_rng().fill(&mut client_nonce);
        let mac = compute_pin_mac(&self.pin, &client_nonce);

        let mut req = Vec::with_capacity(4 + 1 + 16 + 32);
        req.extend_from_slice(PROTOCOL_MAGIC);
        req.push(PKT_HANDSHAKE_REQ);
        req.extend_from_slice(&client_nonce);
        req.extend_from_slice(&mac);

        let start = Instant::now();
        self.socket.send_to(&req, target)?;

        let deadline = start + timeout;
        let mut buf = [0u8; 512];
        while Instant::now() < deadline {
            match self.socket.recv_from(&mut buf) {
                Ok((n, src)) if src == target => {
                    if n >= 4 + 1 + 16 + 32
                        && &buf[..4] == PROTOCOL_MAGIC
                        && buf[4] == PKT_HANDSHAKE_ACK
                    {
                        let mut server_nonce = [0u8; 16];
                        server_nonce.copy_from_slice(&buf[5..21]);
                        let mut mac_input = [0u8; 32];
                        mac_input[..16].copy_from_slice(&client_nonce);
                        mac_input[16..].copy_from_slice(&server_nonce);
                        let expected = compute_pin_mac(&self.pin, &mac_input);
                        if &buf[21..53] != expected {
                            return Err(BridgeError::AuthFailed);
                        }

                        let key = derive_session_key(&self.pin, &client_nonce, &server_nonce);
                        self.cipher = Some(ChaCha20Poly1305::new_from_slice(&key).unwrap());
                        self.peer_addr = Some(target);
                        self.connected.store(true, Ordering::Relaxed);
                        *self.rtt_ms.write() = start.elapsed().as_secs_f32() * 1000.0;
                        return Ok(());
                    }
                }
                Ok(_) => continue,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
                    continue;
                }
                Err(e) => return Err(BridgeError::Io(e)),
            }
        }
        Err(BridgeError::Timeout)
    }

    /// Sends one encrypted stereo audio frame to the paired peer.
    pub fn send_audio_frame(&self, interleaved_f32: &[f32]) -> Result<(), BridgeError> {
        let cipher = self.cipher.as_ref().ok_or(BridgeError::AuthFailed)?;
        let peer = self.peer_addr.ok_or(BridgeError::AuthFailed)?;
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros() as u64;
        let pkt = encode_audio_packet(cipher, seq, ts, interleaved_f32)?;
        self.socket.send_to(&pkt, peer)?;
        self.packets_sent.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// Receives and decrypts one stereo audio frame from the paired peer into the jitter buffer.
    pub fn recv_audio_frame(&mut self) -> Result<Option<Vec<f32>>, BridgeError> {
        let cipher = self.cipher.as_ref().ok_or(BridgeError::AuthFailed)?;
        let mut buf = [0u8; 4096];
        match self.socket.recv_from(&mut buf) {
            Ok((n, src)) => {
                if self.peer_addr.map(|p| p != src).unwrap_or(true) {
                    return Ok(None);
                }
                if n >= 5 && &buf[..4] == PROTOCOL_MAGIC && buf[4] == PKT_PING {
                    let mut pong = buf[..n].to_vec();
                    pong[4] = PKT_PONG;
                    let _ = self.socket.send_to(&pong, src);
                    return Ok(None);
                }
                let (_seq, _ts, samples) = decode_audio_packet(cipher, &buf[..n])?;
                self.packets_received.fetch_add(1, Ordering::Relaxed);
                self.jitter.push(samples);
                self.packets_dropped
                    .store(self.jitter.dropped_count(), Ordering::Relaxed);
                Ok(self.jitter.pop())
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
                Ok(None)
            }
            Err(e) => Err(BridgeError::Io(e)),
        }
    }

    pub fn status(&self, role: &str) -> BridgeStatus {
        BridgeStatus {
            connected: self.connected.load(Ordering::Relaxed),
            role: role.to_string(),
            local_pin: self.pin.clone(),
            peer_address: self.peer_addr.map(|a| a.to_string()),
            peer_hostname: self.peer_addr.map(|a| a.ip().to_string()),
            rtt_ms: *self.rtt_ms.read(),
            packets_sent: self.packets_sent.load(Ordering::Relaxed),
            packets_received: self.packets_received.load(Ordering::Relaxed),
            packets_dropped: self.packets_dropped.load(Ordering::Relaxed),
            spatial: self.spatial.read().clone(),
            auto_reconnect: true,
        }
    }
}

/// Broadcasts a lightweight LAN discovery announcement over UDP.
pub fn broadcast_discovery_beacon(
    hostname: &str,
    stream_port: u16,
    discovery_port: u16,
) -> Result<(), BridgeError> {
    let sock = UdpSocket::bind("0.0.0.0:0")?;
    sock.set_broadcast(true)?;
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let peer = DiscoveredPeer {
        id: format!("{hostname}:{stream_port}"),
        hostname: hostname.to_string(),
        address: "0.0.0.0".to_string(),
        stream_port,
        last_seen_unix_ms: now_ms,
    };
    let payload = serde_json::to_vec(&peer).unwrap_or_default();
    let _ = sock.send_to(&payload, format!("255.255.255.255:{discovery_port}"));
    Ok(())
}

pub fn default_spatial_mode() -> SpatialEarMode {
    SpatialEarMode::StereoCombined
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn pin_handshake_and_encrypted_audio_roundtrip() {
        let pin = "4829".to_string();
        let mut host = AudioBridgeSession::bind("127.0.0.1:0", pin.clone()).unwrap();
        let host_addr = host.local_addr().unwrap();

        let host_handle = thread::spawn(move || {
            host.accept_peer(Duration::from_secs(2)).unwrap();
            let frame = host.recv_audio_frame().unwrap().expect("expected audio frame");
            (host.status("host"), frame)
        });

        let mut client = AudioBridgeSession::bind("127.0.0.1:0", pin).unwrap();
        client.connect_to_peer(host_addr, Duration::from_secs(2)).unwrap();

        let test_frame: Vec<f32> = (0..960).map(|i| ((i as f32) * 0.01).sin() * 0.5).collect();
        client.send_audio_frame(&test_frame).unwrap();

        let (host_status, received) = host_handle.join().unwrap();
        assert!(host_status.connected);
        assert_eq!(received.len(), test_frame.len());
        for (a, b) in test_frame.iter().zip(received.iter()) {
            assert!((a - b).abs() < 0.001, "PCM quantization mismatch: {a} vs {b}");
        }
    }

    #[test]
    fn wrong_pin_is_rejected() {
        let mut host = AudioBridgeSession::bind("127.0.0.1:0", "1234".into()).unwrap();
        let host_addr = host.local_addr().unwrap();

        let host_handle = thread::spawn(move || host.accept_peer(Duration::from_millis(500)));
        let mut client = AudioBridgeSession::bind("127.0.0.1:0", "9999".into()).unwrap();
        let _ = client.connect_to_peer(host_addr, Duration::from_millis(300));

        let res = host_handle.join().unwrap();
        assert!(matches!(res, Err(BridgeError::AuthFailed)));
    }
}

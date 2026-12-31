//! Sound output for Linux over the PulseAudio native protocol (also served by PipeWire).
//! Not part of a build with the feature `silent`.

use crate::device::{play, Call, Choice, Device, Error, Found, Selector, Shared, Stream, System, Want};
use crate::output::Output;
use crate::pcm::{self, Format};
use crate::ring::Feed;
use pulseaudio::protocol::port_info::PortAvailable;
use pulseaudio::protocol::props::PropsUpdateMode;
use pulseaudio::protocol::stream::{BufferAttr, StreamFlags};
use pulseaudio::protocol::{
    self, AuthParams, AuthReply, ChannelMap, Command, CommandReply, CorkStreamParams, CreatePlaybackStreamReply,
    Descriptor, DescriptorFlags, LatencyParams, PlaybackLatency, PlaybackStreamParams, Prop, Props, SampleFormat,
    SampleSpec, ServerInfo, SetClientNameReply, SetStreamNameParams, SinkInfo, SinkInfoList, SubscriptionMask,
    TagStructReader, UpdatePropsParams,
};
use std::cell::{RefCell, RefMut};
use std::ffi::CString;
use std::io::{self, Cursor, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Target server-side playback buffer, matching the 40 ms budget used on Windows.
const BUFFER_MS: u64 = 40;
/// Minimum chunk requested by the server.
const MINREQ_MS: u64 = 10;
/// Maximum frames written in one pass.
const MAX_CHUNK_FRAMES: usize = 4096;
/// When a running stream says nothing for so long, the server is asked for the latency. If it does not answer it is gone;
/// a suspended device keeps its stream and goes on by itself.
const DEAF: Duration = Duration::from_secs(2);
/// The server refuses a cookie of any other length, also one it does not need.
const COOKIE: usize = 256;
/// Handshake and synchronous command timeout.
const REPLY_TIMEOUT: Duration = Duration::from_secs(2);
/// How often playback latency is queried while playing.
const LATENCY_POLL: Duration = Duration::from_millis(150);
/// Longest packet we accept from the server (guards against corrupt headers).
const MAX_PACKET: usize = 16 * 1024 * 1024;
/// Minimum delay between reconnect attempts after the server drops away.
const RECONNECT_MIN: Duration = Duration::from_secs(2);
const RECONNECT_MAX: Duration = Duration::from_secs(10);

const APP_NAME: &str = "gravify";
const APP_ID: &str = "gravify";

/// Unsolicited events sent by the server that matter to device or stream state.
enum ServerEvent {
    /// A device, or which one is the default, has changed.
    Devices,
    Request {
        channel: u32,
        length: u32,
    },
    Killed(u32),
    /// It is on another device, or the server changed how much it holds.
    Buffer {
        channel: u32,
        target_length: u32,
    },
}

fn cstring(text: &str) -> CString {
    let clean: Vec<u8> = text.bytes().filter(|&b| b != 0).collect();
    CString::new(clean).unwrap_or_default()
}

fn format_from_pa(format: SampleFormat) -> Option<Format> {
    match format {
        SampleFormat::Float32Le => Some(Format::F32Le),
        SampleFormat::Float32Be => Some(Format::F32Be),
        SampleFormat::S16Le => Some(Format::S16Le),
        SampleFormat::S16Be => Some(Format::S16Be),
        SampleFormat::S24Le => Some(Format::S24Le),
        SampleFormat::S24Be => Some(Format::S24Be),
        SampleFormat::S24In32Le => Some(Format::S24In32Le),
        SampleFormat::S24In32Be => Some(Format::S24In32Be),
        SampleFormat::S32Le => Some(Format::S32Le),
        SampleFormat::S32Be => Some(Format::S32Be),
        _ => None,
    }
}

fn sink_to_found(sink: &SinkInfo) -> Found {
    let id = sink.name.to_string_lossy().into_owned();
    let prop_desc = sink
        .props
        .get(Prop::DeviceDescription)
        .and_then(|raw| std::ffi::CStr::from_bytes_until_nul(raw).ok())
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty());
    let name = sink
        .description
        .as_ref()
        .map(|d| d.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .or(prop_desc)
        .unwrap_or_else(|| id.clone());
    let available = sink.ports.get(sink.active_port).is_none_or(|p| p.available != PortAvailable::No);
    Found { id, name, available, usual: false }
}

fn stream_props(title: Option<&str>) -> Props {
    let mut props = Props::new();
    let label = title.filter(|t| !t.is_empty()).unwrap_or(APP_NAME);
    props.set(Prop::ApplicationName, cstring(APP_NAME));
    props.set(Prop::ApplicationId, cstring(APP_ID));
    props.set(Prop::MediaRole, c"music");
    props.set(Prop::MediaName, cstring(label));
    // Always, as an update leaves alone what it does not name.
    props.set(Prop::MediaTitle, cstring(label));
    props
}

fn drain_wake(rx: &UnixStream) {
    let mut buf = [0u8; 64];
    let mut reader = rx;
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

fn poll_fds(fds: &mut [libc::pollfd], timeout_ms: i32) -> io::Result<i32> {
    loop {
        // SAFETY: `fds` points to a valid mutable slice of `pollfd` structs for the duration of the call.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
        if n < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        return Ok(n);
    }
}

/// Non-blocking PulseAudio native protocol connection driven on the output thread.
struct Conn {
    sock: UnixStream,
    version: u16,
    seq: u32,
    read_buf: Vec<u8>,
    write_buf: Vec<u8>,
    events: Vec<ServerEvent>,
    alive: bool,
    /// Streams belong to the connection they were made on.
    number: u64,
}

impl Conn {
    fn connect_env() -> Result<Self, Error> {
        let path = pulseaudio::socket_path_from_env().ok_or_else(|| {
            Error(
                "no PulseAudio or PipeWire server found (checked PULSE_SERVER, PULSE_RUNTIME_PATH, XDG_RUNTIME_DIR)"
                    .into(),
            )
        })?;
        let sock = UnixStream::connect(&path)
            .map_err(|e| Error(format!("could not connect to PulseAudio at {}: {e}", path.display())))?;
        let cookie = pulseaudio::cookie_path_from_env().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
        Self::handshake(sock, cookie)
    }

    fn handshake(sock: UnixStream, mut cookie: Vec<u8>) -> Result<Self, Error> {
        cookie.resize(COOKIE, 0);
        sock.set_read_timeout(Some(REPLY_TIMEOUT))
            .map_err(|e| Error(format!("PulseAudio socket setup failed: {e}")))?;
        sock.set_write_timeout(Some(REPLY_TIMEOUT))
            .map_err(|e| Error(format!("PulseAudio socket setup failed: {e}")))?;
        let mut reader = io::BufReader::new(sock);

        let auth = AuthParams { version: protocol::MAX_VERSION, supports_shm: false, supports_memfd: false, cookie };
        protocol::write_command_message(reader.get_mut(), 0, &Command::Auth(auth), protocol::MAX_VERSION)
            .map_err(|e| Error(format!("PulseAudio authentication write failed: {e}")))?;
        let (seq, auth_reply) = protocol::read_reply_message::<AuthReply>(&mut reader, protocol::MAX_VERSION)
            .map_err(|e| Error(format!("PulseAudio authentication failed: {e}")))?;
        if seq != 0 {
            return Err(Error("PulseAudio returned unexpected handshake sequence".into()));
        }
        let version = auth_reply.version.min(protocol::MAX_VERSION);

        let mut props = Props::new();
        props.set(Prop::ApplicationName, cstring(APP_NAME));
        props.set(Prop::ApplicationId, cstring(APP_ID));
        props.set(Prop::ApplicationIconName, cstring(APP_ID));
        props.set(Prop::ApplicationProcessId, cstring(&std::process::id().to_string()));
        props.set(Prop::MediaRole, c"music");

        protocol::write_command_message(reader.get_mut(), 1, &Command::SetClientName(props), version)
            .map_err(|e| Error(format!("PulseAudio client setup failed: {e}")))?;
        let _ = protocol::read_reply_message::<SetClientNameReply>(&mut reader, version)
            .map_err(|e| Error(format!("PulseAudio client name rejected: {e}")))?;

        let mask = SubscriptionMask::SINK | SubscriptionMask::SERVER;
        protocol::write_command_message(reader.get_mut(), 2, &Command::Subscribe(mask), version)
            .map_err(|e| Error(format!("PulseAudio subscribe failed: {e}")))?;
        let _ = protocol::read_ack_message(&mut reader)
            .map_err(|e| Error(format!("PulseAudio subscribe rejected: {e}")))?;

        let leftover = reader.buffer().to_vec();
        let sock = reader.into_inner();
        let _ = sock.set_read_timeout(None);
        let _ = sock.set_write_timeout(None);
        sock.set_nonblocking(true).map_err(|e| Error(format!("PulseAudio non-blocking setup failed: {e}")))?;

        Ok(Self {
            sock,
            version,
            seq: 3,
            read_buf: leftover,
            write_buf: Vec::new(),
            events: Vec::new(),
            alive: true,
            number: 0,
        })
    }

    fn next_seq(&mut self) -> u32 {
        let s = self.seq;
        self.seq = self.seq.wrapping_add(1);
        s
    }

    fn flush_write(&mut self) -> bool {
        while !self.write_buf.is_empty() {
            match self.sock.write(&self.write_buf) {
                Ok(0) => {
                    self.alive = false;
                    return false;
                }
                Ok(n) => {
                    self.write_buf.drain(..n);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return true,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.alive = false;
                    return false;
                }
            }
        }
        true
    }

    fn read_available(&mut self) -> bool {
        let mut chunk = [0u8; 8192];
        loop {
            match self.sock.read(&mut chunk) {
                Ok(0) => {
                    self.alive = false;
                    return false;
                }
                Ok(n) => self.read_buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return true,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.alive = false;
                    return false;
                }
            }
        }
    }

    fn take_packet(&mut self) -> Option<(Descriptor, Vec<u8>)> {
        if self.read_buf.len() < protocol::DESCRIPTOR_SIZE {
            return None;
        }
        let Ok(desc) = protocol::read_descriptor(&mut Cursor::new(&self.read_buf[..protocol::DESCRIPTOR_SIZE])) else {
            self.alive = false;
            return None;
        };
        let len = desc.length as usize;
        if len > MAX_PACKET {
            self.alive = false;
            return None;
        }
        let total = protocol::DESCRIPTOR_SIZE + len;
        if self.read_buf.len() < total {
            return None;
        }
        let payload = self.read_buf[protocol::DESCRIPTOR_SIZE..total].to_vec();
        self.read_buf.drain(..total);
        Some((desc, payload))
    }

    fn record_unsolicited(&mut self, cmd: Command) {
        match cmd {
            // Only of devices and of the server: nothing else was asked for.
            Command::SubscribeEvent(_) => self.events.push(ServerEvent::Devices),
            Command::Request(req) => {
                self.events.push(ServerEvent::Request { channel: req.channel, length: req.length })
            }
            Command::PlaybackStreamKilled(ch) => self.events.push(ServerEvent::Killed(ch)),
            Command::PlaybackStreamMoved(m) => self
                .events
                .push(ServerEvent::Buffer { channel: m.stream_index, target_length: m.buffer_attr.target_length }),
            Command::PlaybackBufferAttrChanged(c) => self
                .events
                .push(ServerEvent::Buffer { channel: c.stream_index, target_length: c.buffer_attr.target_length }),
            _ => {}
        }
    }

    fn pump_unsolicited(&mut self) {
        if !self.alive {
            return;
        }
        let _ = self.flush_write();
        let _ = self.read_available();
        while let Some((desc, payload)) = self.take_packet() {
            if desc.channel != u32::MAX {
                continue;
            }
            let mut cursor = Cursor::new(payload.as_slice());
            if let Ok((_, cmd)) = Command::read_tag_prefixed(&mut cursor, self.version) {
                self.record_unsolicited(cmd);
            }
        }
    }

    /// Takes out what is about devices and tells whether there was anything. What is about a stream stays for it.
    fn devices_changed(&mut self) -> bool {
        let before = self.events.len();
        self.events.retain(|ev| !matches!(ev, ServerEvent::Devices));
        self.events.len() < before
    }

    /// What `poll` should wait for.
    fn interest(&self) -> libc::c_short {
        libc::POLLIN | if self.write_buf.is_empty() { 0 } else { libc::POLLOUT }
    }

    fn encode_command(&mut self, seq: u32, cmd: &Command) -> bool {
        let mut msg = Vec::new();
        if protocol::encode_command_message(&mut msg, seq, cmd, self.version).is_err() {
            return false;
        }
        self.write_buf.extend_from_slice(&msg);
        self.flush_write()
    }

    fn poll_socket(&mut self, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let ms = left.as_millis().min(i32::MAX as u128) as i32;
        let mut fds = [libc::pollfd { fd: self.sock.as_raw_fd(), events: self.interest(), revents: 0 }];
        match poll_fds(&mut fds, ms) {
            Ok(n) if n > 0 => {
                if fds[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                    // Drain any remaining readable bytes before declaring EOF.
                    let _ = self.read_available();
                    if self.read_buf.is_empty() {
                        self.alive = false;
                    }
                }
                true
            }
            Ok(_) => false,
            Err(_) => {
                self.alive = false;
                false
            }
        }
    }

    fn roundtrip<R: CommandReply>(&mut self, cmd: Command) -> Option<R> {
        if !self.alive {
            return None;
        }
        let seq = self.next_seq();
        if !self.encode_command(seq, &cmd) {
            return None;
        }
        let deadline = Instant::now() + REPLY_TIMEOUT;
        while self.alive {
            if !self.flush_write() || !self.read_available() {
                return None;
            }
            while let Some((desc, payload)) = self.take_packet() {
                if desc.channel != u32::MAX {
                    continue;
                }
                let mut cursor = Cursor::new(payload.as_slice());
                let Ok((got_seq, reply_cmd)) = Command::read_tag_prefixed(&mut cursor, self.version) else {
                    continue;
                };
                match reply_cmd {
                    Command::Reply if got_seq == seq => {
                        return TagStructReader::new(&mut cursor, self.version).read().ok();
                    }
                    Command::Error(_) if got_seq == seq => return None,
                    Command::Reply | Command::Error(_) => {}
                    other => self.record_unsolicited(other),
                }
            }
            if !self.poll_socket(deadline) {
                if Instant::now() >= deadline {
                    self.alive = false;
                }
                return None;
            }
        }
        None
    }

    fn roundtrip_ack(&mut self, cmd: Command) -> bool {
        if !self.alive {
            return false;
        }
        let seq = self.next_seq();
        if !self.encode_command(seq, &cmd) {
            return false;
        }
        let deadline = Instant::now() + REPLY_TIMEOUT;
        while self.alive {
            if !self.flush_write() || !self.read_available() {
                return false;
            }
            while let Some((desc, payload)) = self.take_packet() {
                if desc.channel != u32::MAX {
                    continue;
                }
                let mut cursor = Cursor::new(payload.as_slice());
                let Ok((got_seq, reply_cmd)) = Command::read_tag_prefixed(&mut cursor, self.version) else {
                    continue;
                };
                match reply_cmd {
                    Command::Reply if got_seq == seq => return true,
                    Command::Error(_) if got_seq == seq => return false,
                    Command::Reply | Command::Error(_) => {}
                    other => self.record_unsolicited(other),
                }
            }
            if !self.poll_socket(deadline) {
                if Instant::now() >= deadline {
                    self.alive = false;
                }
                return false;
            }
        }
        false
    }

    fn write_audio(&mut self, channel: u32, data: &[u8]) -> bool {
        if !self.alive {
            return false;
        }
        let desc = Descriptor { length: data.len() as u32, channel, offset: 0, flags: DescriptorFlags::empty() };
        let mut header = [0u8; protocol::DESCRIPTOR_SIZE];
        protocol::encode_descriptor(&mut header, &desc);
        self.write_buf.extend_from_slice(&header);
        self.write_buf.extend_from_slice(data);
        let deadline = Instant::now() + Duration::from_millis(200);
        while !self.write_buf.is_empty() && self.alive {
            // Read as well: `poll` returns at once for as long as something is left to read.
            if !self.flush_write() || !self.read_available() {
                return false;
            }
            if !self.write_buf.is_empty() && !self.poll_socket(deadline) {
                return self.alive;
            }
        }
        self.alive
    }
}

type Connect = Box<dyn FnMut() -> Result<Conn, Error> + Send>;

struct Pulse {
    conn: Rc<RefCell<Option<Conn>>>,
    connect: Connect,
    connections: u64,
    /// The devices, when it was possible to ask last.
    known: Vec<Found>,
    shared: Arc<Shared>,
    wake_rx: Rc<UnixStream>,
    reconnect_at: Option<Instant>,
    reconnect_wait: Duration,
}

impl Pulse {
    fn new(conn: Conn, connect: Connect, shared: Arc<Shared>, wake_rx: UnixStream) -> Self {
        Self {
            conn: Rc::new(RefCell::new(Some(conn))),
            connect,
            connections: 0,
            known: Vec::new(),
            shared,
            wake_rx: Rc::new(wake_rx),
            reconnect_at: None,
            reconnect_wait: RECONNECT_MIN,
        }
    }

    fn ensure_connected(&mut self) -> bool {
        let dead = self.conn.borrow().as_ref().is_none_or(|c| !c.alive);
        if !dead {
            return true;
        }
        *self.conn.borrow_mut() = None;
        if let Some(at) = self.reconnect_at {
            if Instant::now() < at {
                return false;
            }
        }
        match (self.connect)() {
            Ok(mut conn) => {
                self.connections += 1;
                conn.number = self.connections;
                *self.conn.borrow_mut() = Some(conn);
                self.reconnect_at = None;
                self.reconnect_wait = RECONNECT_MIN;
                true
            }
            Err(_) => {
                self.reconnect_at = Some(Instant::now() + self.reconnect_wait);
                self.reconnect_wait = (self.reconnect_wait * 2).min(RECONNECT_MAX);
                false
            }
        }
    }

    fn handle_idle_events(&self) {
        let mut guard = self.conn.borrow_mut();
        let Some(conn) = guard.as_mut() else { return };
        conn.pump_unsolicited();
        if conn.devices_changed() || !conn.alive {
            self.shared.change();
        }
    }
}

impl System for Pulse {
    type Stream = PulseStream;
    const LATENCY: bool = true;

    fn list(&mut self) -> Vec<Found> {
        if !self.ensure_connected() {
            self.known.clear();
            return Vec::new();
        }
        let sinks = self.conn.borrow_mut().as_mut().and_then(|c| c.roundtrip::<SinkInfoList>(Command::GetSinkInfoList));
        self.handle_idle_events();
        // `pulseaudio` cannot read the list while a device is being set up. There is word again when that is done.
        let Some(sinks) = sinks else { return self.known.clone() };
        let mut found: Vec<Found> = sinks.iter().map(sink_to_found).collect();
        found.sort_by(|a, b| b.available.cmp(&a.available).then_with(|| a.name.cmp(&b.name)));
        self.known.clone_from(&found);
        found
    }

    fn usual(&mut self) -> Option<String> {
        if !self.ensure_connected() {
            return None;
        }
        let info = self.conn.borrow_mut().as_mut().and_then(|c| c.roundtrip::<ServerInfo>(Command::GetServerInfo));
        self.handle_idle_events();
        info?.default_sink_name.map(|s| s.to_string_lossy().into_owned())
    }

    fn open(&mut self, id: &str, _exclusive: bool) -> Option<PulseStream> {
        if !self.ensure_connected() {
            return None;
        }
        let rate = crate::Silent::RATE;
        let frame_bytes = 2 * Format::F32Le.bytes_per_sample();
        let target = ((u64::from(rate) * BUFFER_MS / 1000) as usize * frame_bytes) as u32;
        let minreq = ((u64::from(rate) * MINREQ_MS / 1000) as usize * frame_bytes) as u32;
        let label = self.shared.label();
        let params = PlaybackStreamParams {
            sample_spec: SampleSpec { format: SampleFormat::Float32Le, channels: 2, sample_rate: rate },
            channel_map: ChannelMap::stereo(),
            sink_index: None,
            sink_name: Some(cstring(id)),
            buffer_attr: BufferAttr {
                max_length: u32::MAX,
                target_length: target,
                pre_buffering: 0,
                minimum_request_length: minreq,
                fragment_size: u32::MAX,
            },
            sync_id: 0,
            // Leave volume control to our own mixer rather than overriding the server stream volume.
            cvolume: None,
            props: stream_props(label.as_deref()),
            formats: Vec::new(),
            flags: StreamFlags {
                start_corked: true,
                adjust_latency: true,
                start_muted: None,
                ..StreamFlags::default()
            },
        };
        let (number, reply) = {
            let mut guard = self.conn.borrow_mut();
            let conn = guard.as_mut()?;
            if conn.devices_changed() {
                self.shared.change();
            }
            // Words for a stream that is closed.
            conn.events.clear();
            (conn.number, conn.roundtrip::<CreatePlaybackStreamReply>(Command::CreatePlaybackStream(params))?)
        };
        let Some(format) =
            (reply.sample_spec.channels == 2).then(|| format_from_pa(reply.sample_spec.format)).flatten()
        else {
            if let Some(c) = self.conn.borrow_mut().as_mut() {
                let _ = c.roundtrip_ack(Command::DeletePlaybackStream(reply.channel));
            }
            return None;
        };
        let frame_bytes = 2 * format.bytes_per_sample();
        let target_bytes = (reply.buffer_attr.target_length as usize).max(frame_bytes);
        Some(PulseStream {
            conn: self.conn.clone(),
            shared: self.shared.clone(),
            wake_rx: self.wake_rx.clone(),
            number,
            channel: reply.channel,
            rate: reply.sample_spec.sample_rate,
            format,
            frame_bytes,
            target_bytes,
            requested: reply.requested_bytes as usize,
            dead: false,
            corked: true,
            bytes: Vec::new(),
            latency: Duration::from_micros(reply.stream_latency),
            asked: None,
        })
    }

    fn sleep(&mut self, longest: Option<Duration>) {
        let sock = self.conn.borrow().as_ref().filter(|c| c.alive).map(|c| (c.sock.as_raw_fd(), c.interest()));
        let wake_fd = self.wake_rx.as_raw_fd();
        // Nobody tells when a server is there again. It is looked for every 10 s at the latest, also in a pause.
        let again = self.reconnect_at.map_or(Duration::ZERO, |at| at.saturating_duration_since(Instant::now()));
        let longest = if sock.is_some() { longest } else { Some(longest.map_or(again, |time| time.min(again))) };
        // Rounded up, or the last millisecond would be spent running in circles.
        let timeout_ms = longest.map_or(-1, |d| d.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32);
        if let Some((fd, events)) = sock {
            let mut fds = [
                libc::pollfd { fd, events, revents: 0 },
                libc::pollfd { fd: wake_fd, events: libc::POLLIN, revents: 0 },
            ];
            let _ = poll_fds(&mut fds, timeout_ms);
            if fds[1].revents & libc::POLLIN != 0 {
                drain_wake(&self.wake_rx);
            }
            if fds[0].revents != 0 {
                self.handle_idle_events();
            }
        } else {
            let mut fds = [libc::pollfd { fd: wake_fd, events: libc::POLLIN, revents: 0 }];
            let _ = poll_fds(&mut fds, timeout_ms);
            if fds[0].revents & libc::POLLIN != 0 {
                drain_wake(&self.wake_rx);
            }
            if self.reconnect_at.is_none_or(|at| Instant::now() >= at) {
                self.shared.change();
            }
        }
    }
}

struct PulseStream {
    conn: Rc<RefCell<Option<Conn>>>,
    shared: Arc<Shared>,
    wake_rx: Rc<UnixStream>,
    /// Of the connection.
    number: u64,
    channel: u32,
    rate: u32,
    format: Format,
    frame_bytes: usize,
    target_bytes: usize,
    requested: usize,
    dead: bool,
    corked: bool,
    bytes: Vec<u8>,
    latency: Duration,
    /// When the server was asked for the latency.
    asked: Option<Instant>,
}

impl PulseStream {
    /// The connection this stream was made on, if it is still that one.
    fn conn(&self) -> Option<RefMut<'_, Conn>> {
        RefMut::filter_map(self.conn.borrow_mut(), |c| c.as_mut().filter(|c| c.number == self.number)).ok()
    }

    fn drain_events(&mut self) -> bool {
        let Some(mut conn) = self.conn() else {
            self.dead = true;
            return false;
        };
        conn.pump_unsolicited();
        let changed = conn.devices_changed() || !conn.alive;
        let (alive, events) = (conn.alive, std::mem::take(&mut conn.events));
        drop(conn);
        self.dead |= !alive;
        if changed {
            self.shared.change();
        }
        for ev in events {
            match ev {
                ServerEvent::Request { channel, length } if channel == self.channel => {
                    self.requested = self.requested.saturating_add(length as usize);
                }
                ServerEvent::Killed(ch) if ch == self.channel => self.dead = true,
                ServerEvent::Buffer { channel, target_length } if channel == self.channel => {
                    if target_length > 0 {
                        self.target_bytes = (target_length as usize).max(self.frame_bytes);
                    }
                    self.asked = None;
                }
                _ => {}
            }
        }
        changed
    }
}

impl Stream for PulseStream {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn size(&self) -> usize {
        (self.target_bytes / self.frame_bytes).max(1)
    }

    fn room(&mut self) -> Option<usize> {
        self.drain_events();
        if self.dead {
            return None;
        }
        Some((self.requested / self.frame_bytes).min(MAX_CHUNK_FRAMES))
    }

    fn give(&mut self, frames: &[f32]) -> bool {
        if frames.is_empty() {
            return true;
        }
        self.format.write_stereo(frames, &mut self.bytes);
        let ok = self.conn().is_some_and(|mut c| c.write_audio(self.channel, &self.bytes));
        if ok {
            self.requested = self.requested.saturating_sub(self.bytes.len());
        } else {
            self.dead = true;
        }
        ok
    }

    fn start(&mut self) -> bool {
        let ok = self.conn().is_some_and(|mut c| {
            c.roundtrip_ack(Command::CorkPlaybackStream(CorkStreamParams { channel: self.channel, cork: false }))
        });
        if ok {
            self.corked = false;
            self.asked = None;
        } else {
            self.dead = true;
        }
        ok
    }

    fn stop(&mut self) {
        if let Some(mut conn) = self.conn() {
            let _ =
                conn.roundtrip_ack(Command::CorkPlaybackStream(CorkStreamParams { channel: self.channel, cork: true }));
            let _ = conn.roundtrip_ack(Command::FlushPlaybackStream(self.channel));
        }
        self.corked = true;
        self.latency = Duration::ZERO;
    }

    fn wait(&mut self) -> Want {
        let began = Instant::now();
        loop {
            let changed = self.drain_events();
            if self.dead {
                return Want::Gone;
            }
            if changed {
                return Want::Called;
            }
            if self.requested >= self.frame_bytes {
                return Want::Sound;
            }
            let left = DEAF.saturating_sub(began.elapsed());
            if left.is_zero() {
                return Want::Called;
            }
            let Some((fd, events)) = self.conn().map(|c| (c.sock.as_raw_fd(), c.interest())) else {
                self.dead = true;
                return Want::Gone;
            };
            let mut fds = [
                libc::pollfd { fd, events, revents: 0 },
                libc::pollfd { fd: self.wake_rx.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            ];
            match poll_fds(&mut fds, left.as_micros().div_ceil(1000) as i32) {
                Ok(_) => {
                    if fds[1].revents & libc::POLLIN != 0 {
                        drain_wake(&self.wake_rx);
                        return Want::Called;
                    }
                    if fds[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                        let _ = self.drain_events();
                        if self.dead {
                            return Want::Gone;
                        }
                    }
                }
                Err(_) => {
                    self.dead = true;
                    return Want::Gone;
                }
            }
        }
    }

    fn latency(&mut self) -> Duration {
        if self.corked || self.dead {
            return Duration::ZERO;
        }
        if self.asked.is_none_or(|at| at.elapsed() >= LATENCY_POLL) {
            self.asked = Some(Instant::now());
            let info = self.conn().and_then(|mut c| {
                c.roundtrip::<PlaybackLatency>(Command::GetPlaybackLatency(LatencyParams {
                    channel: self.channel,
                    now: SystemTime::now(),
                }))
            });
            if let Some(info) = info {
                let bytes_per_sec = u64::from(self.rate) * self.frame_bytes as u64;
                // `playing` is still false right after the start, but what was given waits all the same.
                self.latency =
                    pcm::latency_from_offsets(info.sink_usec, info.write_offset, info.read_offset, bytes_per_sec);
            }
        }
        self.latency
    }

    fn set_label(&mut self, title: Option<&str>) {
        let Some(mut conn) = self.conn() else { return };
        let props = stream_props(title);
        let _ = conn.roundtrip_ack(Command::UpdatePlaybackStreamProplist(UpdatePropsParams {
            index: self.channel,
            mode: PropsUpdateMode::Replace,
            props,
        }));
        let name = cstring(title.filter(|t| !t.is_empty()).unwrap_or(APP_NAME));
        let _ = conn.roundtrip_ack(Command::SetPlaybackStreamName(SetStreamNameParams { index: self.channel, name }));
    }
}

impl Drop for PulseStream {
    fn drop(&mut self) {
        if let Some(mut conn) = self.conn() {
            if conn.alive {
                let seq = conn.next_seq();
                let _ = conn.encode_command(seq, &Command::DeletePlaybackStream(self.channel));
            }
        }
    }
}

fn start_with_conn(
    conn: Conn,
    connect: Connect,
    feed: Feed,
    choice: Choice,
    tell: impl Fn(Vec<Found>) + Send + 'static,
) -> Result<(Box<dyn Output>, Selector), Error> {
    let (wake_tx, wake_rx) =
        UnixStream::pair().map_err(|e| Error(format!("could not create wakeup pipe for PulseAudio: {e}")))?;
    wake_tx.set_nonblocking(true).map_err(|e| Error(format!("wakeup pipe setup failed: {e}")))?;
    wake_rx.set_nonblocking(true).map_err(|e| Error(format!("wakeup pipe setup failed: {e}")))?;

    let shared = Arc::new(Shared::new(choice));
    let tx = Arc::new(wake_tx);
    let call: Call = Arc::new(move || {
        let _ = (&*tx).write(&[1]);
    });
    let selector = Selector { shared: shared.clone(), call };
    let thread = std::thread::Builder::new()
        .name("output".into())
        .spawn(move || {
            let system = Pulse::new(conn, connect, shared.clone(), wake_rx);
            play(feed, crate::Silent::RATE, system, &shared, tell);
        })
        .map_err(|e| Error(format!("could not start PulseAudio output thread: {e}")))?;
    Ok((Box::new(Device { selector: selector.clone(), thread: Some(thread) }), selector))
}

/// Connects to PulseAudio or PipeWire and starts the output thread.
/// Returns a clear error immediately when no sound server is available.
pub fn start(
    feed: Feed,
    choice: Choice,
    tell: impl Fn(Vec<Found>) + Send + 'static,
) -> Result<(Box<dyn Output>, Selector), Error> {
    let conn = Conn::connect_env()?;
    start_with_conn(conn, Box::new(Conn::connect_env), feed, choice, tell)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ring::ring;
    use pulseaudio::protocol::port_info::{PortDirection, PortInfo, PortType};
    use pulseaudio::protocol::{AuthReply, ChannelVolume, PulseError, SinkFlags, SinkState, SubscriptionEvent};
    use pulseaudio::protocol::{SubscriptionEventFacility, SubscriptionEventType};
    use std::io::BufReader;
    use std::sync::mpsc;

    fn fake_sink(index: u32, name: &str, desc: &str, available: PortAvailable) -> SinkInfo {
        SinkInfo {
            index,
            name: cstring(name),
            description: Some(cstring(desc)),
            props: Props::new(),
            state: SinkState::Idle,
            sample_spec: SampleSpec { format: SampleFormat::Float32Le, channels: 2, sample_rate: 44100 },
            channel_map: ChannelMap::stereo(),
            cvolume: ChannelVolume::norm(2),
            flags: SinkFlags::empty(),
            ports: vec![PortInfo {
                name: cstring("out"),
                description: None,
                dir: PortDirection::Input,
                priority: 0,
                available,
                availability_group: None,
                port_type: PortType::Unknown,
            }],
            active_port: 0,
            ..Default::default()
        }
    }

    #[test]
    fn missing_server_returns_clear_error_without_panic() {
        let (client, server) = UnixStream::pair().unwrap();
        drop(server);
        let err = Conn::handshake(client, Vec::new()).err().expect("dead socket must fail");
        assert!(!err.0.is_empty());
    }

    #[test]
    fn sink_mapping_uses_description_and_port_availability() {
        let plugged = fake_sink(0, "alsa.speakers", "Speakers", PortAvailable::Yes);
        let unplugged = fake_sink(1, "alsa.hdmi", "HDMI", PortAvailable::No);
        let f0 = sink_to_found(&plugged);
        let f1 = sink_to_found(&unplugged);
        assert_eq!((f0.id.as_str(), f0.name.as_str(), f0.available), ("alsa.speakers", "Speakers", true));
        assert_eq!((f1.id.as_str(), f1.name.as_str(), f1.available), ("alsa.hdmi", "HDMI", false));
        let nameless =
            SinkInfo { description: None, ports: Vec::new(), ..fake_sink(2, "alsa.usb", "", PortAvailable::No) };
        for sink in [&nameless, &fake_sink(2, "alsa.usb", "", PortAvailable::Yes)] {
            let f = sink_to_found(sink);
            assert_eq!((f.name.as_str(), f.available), ("alsa.usb", true));
        }
    }

    /// A server with two devices, on a thread of its own.
    #[derive(Clone, Copy, Default)]
    struct Fake {
        /// The other device becomes the default as soon as something plays.
        switches: bool,
        /// Asks a stream for frames before it answers with the list of devices.
        asks_meanwhile: bool,
    }

    /// Waits between two requests, so that the test hears about twice as fast as people do.
    const PACE: Duration = Duration::from_millis(5);
    const ASKED: u32 = 800;

    impl Fake {
        fn connect(self, log: &mpsc::Sender<String>) -> (Result<Conn, Error>, UnixStream) {
            let (client, server) = UnixStream::pair().unwrap();
            let (log, plug) = (log.clone(), server.try_clone().unwrap());
            std::thread::spawn(move || self.serve(server, log));
            (Conn::handshake(client, Vec::new()), plug)
        }

        fn serve(self, server_sock: UnixStream, log_tx: mpsc::Sender<String>) {
            let mut r = BufReader::new(server_sock);
            let ver = protocol::MAX_VERSION;
            let sinks = vec![
                fake_sink(0, "sink.a", "Speakers", PortAvailable::Yes),
                fake_sink(1, "sink.b", "Headphones", PortAvailable::Yes),
            ];
            let mut default_sink = "sink.a".to_owned();
            let mut sent_switch = !self.switches;

            while let Ok(desc) = protocol::read_descriptor(&mut r) {
                let mut payload = vec![0u8; desc.length as usize];
                if r.read_exact(&mut payload).is_err() {
                    break;
                }
                if desc.channel != u32::MAX {
                    let _ = log_tx.send(format!("audio:{}", payload.len()));
                    std::thread::sleep(PACE);
                    let _ = protocol::write_command_message(
                        r.get_mut(),
                        u32::MAX,
                        &Command::Request(protocol::Request { channel: desc.channel, length: 3528 }),
                        ver,
                    );
                    continue;
                }
                let mut cur = Cursor::new(payload.as_slice());
                let Ok((seq, cmd)) = Command::read_tag_prefixed(&mut cur, ver) else { break };
                match cmd {
                    Command::Auth(auth) if auth.cookie.len() != 256 => {
                        let _ = protocol::write_error(r.get_mut(), seq, &PulseError::Protocol);
                    }
                    Command::Auth(_) => {
                        let _ = protocol::write_reply_message(
                            r.get_mut(),
                            seq,
                            &AuthReply { version: ver, use_shm: false, use_memfd: false },
                            ver,
                        );
                    }
                    Command::SetClientName(props) => {
                        let app = props
                            .get(Prop::ApplicationName)
                            .and_then(|b| std::ffi::CStr::from_bytes_until_nul(b).ok())
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let _ = log_tx.send(format!("client:{app}"));
                        let _ =
                            protocol::write_reply_message(r.get_mut(), seq, &SetClientNameReply { client_id: 1 }, ver);
                    }
                    Command::Subscribe(_) => {
                        let _ = protocol::write_ack_message(r.get_mut(), seq);
                    }
                    Command::GetSinkInfoList => {
                        if self.asks_meanwhile {
                            let ask = Command::Request(protocol::Request { channel: 0, length: ASKED });
                            let _ = protocol::write_command_message(r.get_mut(), u32::MAX, &ask, ver);
                        }
                        let _ = protocol::write_reply_message(r.get_mut(), seq, &sinks, ver);
                    }
                    Command::GetServerInfo => {
                        let info = ServerInfo { default_sink_name: Some(cstring(&default_sink)), ..Default::default() };
                        let _ = protocol::write_reply_message(r.get_mut(), seq, &info, ver);
                    }
                    Command::CreatePlaybackStream(p) => {
                        assert!(p.cvolume.is_none(), "volume must stay in our own mixer");
                        assert!(p.flags.start_corked);
                        let sink = p.sink_name.as_ref().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                        let _ = log_tx.send(format!("open:{sink}"));
                        let reply = CreatePlaybackStreamReply {
                            channel: 0,
                            stream_index: 10,
                            requested_bytes: 7056,
                            buffer_attr: BufferAttr {
                                max_length: 14112,
                                target_length: 7056,
                                pre_buffering: 0,
                                minimum_request_length: 3528,
                                fragment_size: 0,
                            },
                            sample_spec: p.sample_spec,
                            channel_map: p.channel_map,
                            stream_latency: 50_000,
                            sink_index: 0,
                            sink_name: p.sink_name,
                            suspended: false,
                            ..Default::default()
                        };
                        let _ = protocol::write_reply_message(r.get_mut(), seq, &reply, ver);
                    }
                    Command::CorkPlaybackStream(c) => {
                        let _ = log_tx.send(format!("cork:{}", c.cork));
                        let _ = protocol::write_ack_message(r.get_mut(), seq);
                        if !c.cork && !sent_switch {
                            sent_switch = true;
                            default_sink = "sink.b".to_owned();
                            let _ = protocol::write_command_message(
                                r.get_mut(),
                                u32::MAX,
                                &Command::SubscribeEvent(SubscriptionEvent {
                                    event_facility: SubscriptionEventFacility::Server,
                                    event_type: SubscriptionEventType::Changed,
                                    index: None,
                                }),
                                ver,
                            );
                        }
                    }
                    Command::FlushPlaybackStream(_) => {
                        let _ = log_tx.send("flush".into());
                        let _ = protocol::write_ack_message(r.get_mut(), seq);
                    }
                    Command::UpdatePlaybackStreamProplist(u) => {
                        let title = u
                            .props
                            .get(Prop::MediaName)
                            .and_then(|b| std::ffi::CStr::from_bytes_until_nul(b).ok())
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let _ = log_tx.send(format!("label:{title}"));
                        let _ = protocol::write_ack_message(r.get_mut(), seq);
                    }
                    Command::SetPlaybackStreamName(_) => {
                        let _ = protocol::write_ack_message(r.get_mut(), seq);
                    }
                    Command::GetPlaybackLatency(_) => {
                        let lat = PlaybackLatency {
                            sink_usec: 80_000,
                            source_usec: 0,
                            playing: true,
                            local_time: SystemTime::UNIX_EPOCH,
                            remote_time: SystemTime::UNIX_EPOCH,
                            write_offset: 35_280,
                            read_offset: 0,
                            underrun_for: 0,
                            playing_for: 0,
                        };
                        let _ = protocol::write_reply_message(r.get_mut(), seq, &lat, ver);
                    }
                    Command::DeletePlaybackStream(_) => {
                        let _ = log_tx.send("delete".into());
                        let _ = protocol::write_ack_message(r.get_mut(), seq);
                    }
                    _ => {
                        let _ = protocol::write_ack_message(r.get_mut(), seq);
                    }
                }
            }
        }
    }

    fn system(server: Fake, log: &mpsc::Sender<String>, connect: Connect) -> (Pulse, UnixStream) {
        let (conn, plug) = server.connect(log);
        let (_, wake) = UnixStream::pair().unwrap();
        (Pulse::new(conn.unwrap(), connect, Arc::new(Shared::new(Choice::default())), wake), plug)
    }

    fn unplug(server: UnixStream) {
        server.shutdown(std::net::Shutdown::Both).unwrap();
    }

    #[test]
    fn a_request_that_comes_with_the_list_of_devices_is_not_lost() {
        let (log, _seen) = mpsc::channel();
        let (mut system, _plug) =
            system(Fake { asks_meanwhile: true, ..Fake::default() }, &log, Box::new(|| unreachable!()));
        let mut stream = system.open("sink.a", false).unwrap();
        let before = stream.room().unwrap();
        assert_eq!(system.list().len(), 2);
        assert_eq!(stream.room().unwrap(), before + ASKED as usize / 8);
    }

    #[test]
    fn a_stream_does_not_go_on_with_another_connection() {
        let (log, _seen) = mpsc::channel();
        let again = log.clone();
        let connect = Box::new(move || Fake::default().connect(&again).0);
        let (mut system, plug) = system(Fake::default(), &log, connect);
        let mut stream = system.open("sink.a", false).unwrap();
        assert!(stream.room().is_some());
        unplug(plug);
        // The first question finds out that nobody is there, the second one goes to the new server.
        system.list();
        assert_eq!(system.list().len(), 2);
        assert_eq!(stream.room(), None, "the new server does not know this stream");
        drop(stream);
        assert!(system.open("sink.a", false).unwrap().room().is_some());
    }

    #[test]
    fn a_server_that_comes_back_is_found_while_nothing_plays() {
        let (log, _seen) = mpsc::channel();
        let (conn, plug) = Fake::default().connect(&log);
        let mut tries = 0;
        let connect = Box::new(move || {
            tries += 1;
            if tries == 1 {
                Err(Error("not yet".into()))
            } else {
                Fake::default().connect(&log).0
            }
        });
        let (_feeder, _knobs, feed) = ring(64, crate::Silent::RATE, 1.0);
        let (told, tells) = mpsc::channel();
        let tell = move |found: Vec<Found>| {
            let _ = told.send(found.len());
        };
        let _out = start_with_conn(conn.unwrap(), connect, feed, Choice::default(), tell).unwrap();
        let wait = || tells.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(wait(), 2);
        unplug(plug);
        assert_eq!((wait(), wait()), (0, 2));
    }

    #[test]
    fn protocol_roundtrip_lists_plays_labels_corks_and_reports_latency() {
        let (log_tx, log_rx) = mpsc::channel::<String>();
        let (conn, _plug) = Fake { switches: true, ..Fake::default() }.connect(&log_tx);
        let (mut feeder, knobs, feed) = ring(1 << 15, crate::Silent::RATE, 1.0);
        let (told_tx, told_rx) = mpsc::channel();
        let (out, _selector) =
            start_with_conn(conn.unwrap(), Box::new(|| unreachable!()), feed, Choice::default(), move |f| {
                let _ = told_tx.send(f);
            })
            .expect("start");

        let found = told_rx.recv_timeout(Duration::from_secs(5)).expect("initial device list");
        assert_eq!(found.len(), 2);
        assert!(found.iter().any(|d| d.id == "sink.a" && d.usual));

        out.label(Some("Test Song"));
        feeder.write(&[0.25; 60_000]);
        knobs.play(true);
        out.wake();

        let (mut seen, mut followed) = (Vec::new(), false);
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(5) {
            if let Ok(item) = log_rx.recv_timeout(Duration::from_millis(50)) {
                seen.push(item);
            }
            // 80 ms in the device and 100 ms in the server.
            let behind = knobs.heard() - knobs.sounding();
            if seen.iter().any(|s| s == "open:sink.b") && (7938..7938 + 1000).contains(&behind) {
                followed = true;
                break;
            }
        }
        assert!(followed, "the position waits for the latency: {} {}", knobs.heard(), knobs.sounding());
        assert!(seen.iter().any(|s| s == "client:gravify"), "{seen:?}");
        assert!(seen.iter().any(|s| s == "open:sink.a"), "{seen:?}");
        assert!(seen.iter().any(|s| s == "label:Test Song"), "{seen:?}");
        assert!(seen.iter().any(|s| s == "open:sink.b"), "should follow default sink change: {seen:?}");

        knobs.play(false);
        out.wake();
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(5) {
            if let Ok(item) = log_rx.recv_timeout(Duration::from_millis(50)) {
                seen.push(item);
                if seen.iter().any(|s| s == "flush") {
                    break;
                }
            }
        }
        assert!(seen.iter().any(|s| s == "cork:true"), "{seen:?}");
        assert!(seen.iter().any(|s| s == "flush"), "{seen:?}");

        drop(out);
    }
}

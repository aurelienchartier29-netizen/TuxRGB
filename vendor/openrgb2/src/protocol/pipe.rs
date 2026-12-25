//! Pipelined LED updates (TuxRGB patch).
//!
//! On SDK v6 the server acknowledges every packet, after the controller's
//! write that is in progress. Waiting for the acknowledge of every
//! controller before the next frame ties all of them to the slowest one:
//! with SMBus RAM or an I2C graphics card (hundreds of milliseconds per
//! write), a mouse or a motherboard header updated once a second, or less.
//!
//! [`LedPipe`] is a connection of its own for colours: the packets of a frame
//! are written together, without waiting, and the acknowledges handed back
//! with their controller id as they come. The caller keeps at most one packet
//! in flight per controller, so every controller is updated as fast as it can
//! be, independently, without a queue building up on the server.

use std::collections::VecDeque;
use std::fmt::Debug;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, ToSocketAddrs};

use super::data::{Color, ModeData, RawString};
use crate::{
    Acknowledge, DeserFromBuf, OpenRgbError, OpenRgbMessageHeader, OpenRgbResult,
    OpenRgbWritePacket, PacketId, ProtocolStream, ReceivedMessage, SerToBuf, WriteMessage,
};

/// The server acknowledged a packet for a controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PipeAck {
    /// Controller id the packet was for.
    pub controller_id: u32,
    /// `false` if the server refused the packet (unknown controller, bad data).
    pub ok: bool,
}

impl PipeAck {
    /// Bytes of an acknowledge on the connection.
    pub const SIZE: usize = HEADER + 8;
}

const HEADER: usize = 16;

/// Connection dedicated to LED / mode-colour updates, see the module docs.
pub struct LedPipe {
    stream: TcpStream,
    protocol_version: u32,
    /// Packets to be written by the next [`LedPipe::flush`].
    queued: Vec<u8>,
    /// The beginning of a packet whose end has not arrived yet.
    received: Vec<u8>,
    acks: VecDeque<PipeAck>,
    list_updated: bool,
    detecting: bool,
    detections: u32,
}

impl Debug for LedPipe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LedPipe")
            .field("protocol_version", &self.protocol_version)
            .finish_non_exhaustive()
    }
}

#[cfg(unix)]
impl std::os::fd::AsRawFd for LedPipe {
    fn as_raw_fd(&self) -> std::os::fd::RawFd {
        self.stream.as_raw_fd()
    }
}

impl LedPipe {
    /// Connects and negotiates SDK v6 (acknowledges are required).
    ///
    /// # Errors
    ///
    /// Connection failure, or a server older than SDK v6.
    pub async fn connect(
        addr: impl ToSocketAddrs + Debug + Copy,
        client_name: &str,
    ) -> OpenRgbResult<Self> {
        Self::connect_with_token(addr, client_name, None).await
    }

    /// [`LedPipe::connect`], sending `token` first to TuxRGB's own server
    /// (see [`crate::OpenRgbClient::connect_to_with_token`]).
    ///
    /// # Errors
    ///
    /// Connection failure, or a server older than SDK v6.
    pub async fn connect_with_token(
        addr: impl ToSocketAddrs + Debug + Copy,
        client_name: &str,
        token: Option<&str>,
    ) -> OpenRgbResult<Self> {
        let version = crate::protocol::DEFAULT_PROTOCOL;
        let mut stream = ProtocolStream::connect(addr, version, token.map(str::as_bytes))
            .await
            .map_err(|source| OpenRgbError::ConnectionError {
                addr: format!("{addr:?}"),
                source,
            })?;
        let protocol_version = stream.agree_on_version().await?;
        if protocol_version < 6 {
            return Err(OpenRgbError::ProtocolError(format!(
                "pipelined updates need SDK v6, the server speaks v{protocol_version}"
            )));
        }
        stream
            .write(0, PacketId::SetClientName, &RawString(client_name))
            .await?;
        Ok(Self {
            // (Read without a buffer so far: nothing of what follows is lost.)
            stream: stream.into_tcp(),
            protocol_version,
            queued: Vec::new(),
            received: Vec::new(),
            acks: VecDeque::new(),
            list_updated: false,
            detecting: false,
            detections: 0,
        })
    }

    fn queue<T: SerToBuf>(
        &mut self,
        controller_id: u32,
        packet_id: PacketId,
        data: T,
    ) -> OpenRgbResult<()> {
        let mut body = WriteMessage::new(self.protocol_version);
        data.serialize(&mut body)?;
        let mut head = WriteMessage::with_capacity(0, HEADER);
        head.write_slice(&OpenRgbMessageHeader::MAGIC);
        head.write_u32(controller_id);
        head.write_value(packet_id)?;
        head.write_u32(body.len() as u32);
        self.queued.extend_from_slice(head.bytes());
        self.queued.extend_from_slice(body.bytes());
        Ok(())
    }

    /// Prepares the colours of every LED of a controller, sent by the next
    /// [`LedPipe::flush`].
    ///
    /// # Errors
    ///
    /// Colours that cannot be written.
    pub fn queue_leds(&mut self, controller_id: u32, colors: &[Color]) -> OpenRgbResult<()> {
        self.queue(
            controller_id,
            PacketId::RGBControllerUpdateLeds,
            &OpenRgbWritePacket::new(colors),
        )
    }

    /// Prepares a mode (single-colour controllers: the colour lives in the
    /// mode), sent by the next [`LedPipe::flush`].
    ///
    /// # Errors
    ///
    /// A mode that cannot be written.
    pub fn queue_mode(&mut self, controller_id: u32, mode: &ModeData) -> OpenRgbResult<()> {
        self.queue(
            controller_id,
            PacketId::RGBControllerUpdateMode,
            &OpenRgbWritePacket::new((mode.id() as u32, mode)),
        )
    }

    /// Sends what was prepared, in one go.
    ///
    /// # Errors
    ///
    /// The connection is broken.
    pub async fn flush(&mut self) -> OpenRgbResult<()> {
        if !self.queued.is_empty() {
            self.stream.write_all(&self.queued).await?;
            self.queued.clear();
        }
        Ok(())
    }

    /// Waits until the server says something: acknowledges (see
    /// [`LedPipe::ack`]) or news, which are noted. Cancellation safe.
    ///
    /// # Errors
    ///
    /// The connection is broken, or closed.
    pub async fn listen(&mut self) -> OpenRgbResult<()> {
        if self.acks.is_empty() {
            self.received.reserve(4096);
            let read = self.stream.read_buf(&mut self.received).await?;
            self.understand(read)?;
        }
        Ok(())
    }

    /// Reads what has already arrived, without waiting.
    ///
    /// # Errors
    ///
    /// The connection is broken, or closed.
    pub fn collect(&mut self) -> OpenRgbResult<()> {
        self.received.reserve(4096);
        match self.stream.try_read_buf(&mut self.received) {
            Ok(read) => self.understand(read),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// An acknowledge that was read.
    pub fn ack(&mut self) -> Option<PipeAck> {
        self.acks.pop_front()
    }

    /// Next acknowledge, waited for. Cancellation safe.
    ///
    /// # Errors
    ///
    /// The connection is broken, or closed.
    pub async fn next_ack(&mut self) -> OpenRgbResult<PipeAck> {
        loop {
            if let Some(ack) = self.ack() {
                return Ok(ack);
            }
            self.listen().await?;
        }
    }

    /// Bytes read so far of a packet that has not arrived whole.
    pub fn begun(&self) -> usize {
        self.received.len()
    }

    /// `true` once after the server announced a new device list.
    pub fn take_list_updated(&mut self) -> bool {
        std::mem::take(&mut self.list_updated)
    }

    /// `true` until [`LedPipe::take_list_updated`] is asked, once the
    /// server announced a new device list.
    pub fn list_updated(&self) -> bool {
        self.list_updated
    }

    /// `true` while the server is looking for devices: the list is not
    /// complete. As far as this connection was told.
    pub fn detecting(&self) -> bool {
        self.detecting
    }

    /// How many times the server has finished looking for devices. As far as
    /// this connection was told.
    pub fn detections(&self) -> u32 {
        self.detections
    }

    /// Every packet that is whole.
    fn understand(&mut self, read: usize) -> OpenRgbResult<()> {
        if read == 0 {
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
        }
        let received = std::mem::take(&mut self.received);
        let mut rest = &received[..];
        while rest.len() >= HEADER {
            // (The header is the same in every version.)
            let mut head = ReceivedMessage::new(&rest[..HEADER], 0);
            let header = OpenRgbMessageHeader::deserialize(&mut head)?;
            header.check_size()?;
            let whole = HEADER + header.packet_size as usize;
            if rest.len() < whole {
                break;
            }
            self.note(&header, &rest[HEADER..whole])?;
            rest = &rest[whole..];
        }
        let done = received.len() - rest.len();
        self.received = received;
        self.received.drain(..done);
        Ok(())
    }

    fn note(&mut self, header: &OpenRgbMessageHeader, data: &[u8]) -> OpenRgbResult<()> {
        match header.packet_id {
            PacketId::Acknowledge => {
                let mut msg = ReceivedMessage::new(data, self.protocol_version);
                let ack = Acknowledge::deserialize(&mut msg)?;
                self.acks.push_back(PipeAck {
                    controller_id: header.device_id,
                    ok: ack.status_code.is_ok(),
                });
            }
            // The beginning and the end of a detection (its progress too:
            // this connection may be younger than it), and a new list of
            // devices (hot-plug). The rest is not needed here.
            PacketId::DetectionStarted | PacketId::DetectionProgressChanged => {
                self.detecting = true;
            }
            PacketId::DetectionComplete => {
                self.detecting = false;
                self.detections += 1;
                self.list_updated = true;
            }
            PacketId::DeviceListUpdated => self.list_updated = true,
            _ => {}
        }
        Ok(())
    }
}

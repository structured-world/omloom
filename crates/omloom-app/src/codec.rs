use bytes::Buf;
use omloom_contracts::{Limits, MemoryBudget, WorkspaceRequest, workspace::WatchRequest};
use std::marker::PhantomData;
use tokio::sync::{Semaphore, SemaphorePermit};
use tonic::{
    Code, Status,
    codec::{Codec, DecodeBuf, Decoder},
};

// Slots are acquired before prost allocates and live through application work.
// Each frame has a separately enforced 16 MiB conservative allocation envelope.
static FRAMES: Semaphore = Semaphore::const_new(8);
pub struct Received {
    pub(crate) admitted: WorkspaceRequest,
    _slot: SemaphorePermit<'static>,
}

/// Decides what one received frame costs before anything is allocated for it.
pub trait AdmittedFrame: Sized + Send + 'static {
    fn admit(frame: &[u8]) -> Result<Self, Status>;
}
fn invalid_frame() -> Status {
    super::status(
        Code::InvalidArgument,
        "INVALID_FRAME",
        "The application frame is malformed or exceeds its fixed resource bounds.",
    )
}
impl AdmittedFrame for Received {
    fn admit(frame: &[u8]) -> Result<Self, Status> {
        let slot = FRAMES.try_acquire().map_err(|_| {
            super::status(
                Code::ResourceExhausted,
                "BUSY",
                "The local host is busy. Retry this request.",
            )
        })?;
        let limits = Limits {
            bytes: super::FRAME_LIMIT,
            ..Default::default()
        };
        let budget = MemoryBudget::new(16 * 1_048_576);
        let admitted = omloom_contracts::decode_workspace(frame, limits, &budget)
            .map_err(|_| invalid_frame())?;
        Ok(Self {
            admitted,
            _slot: slot,
        })
    }
}
impl AdmittedFrame for WatchRequest {
    // The message has no fields, so any byte is an unknown field. It takes no
    // request slot: an open stream must not hold capacity needed by reads.
    fn admit(frame: &[u8]) -> Result<Self, Status> {
        if frame.is_empty() {
            Ok(Self {})
        } else {
            Err(invalid_frame())
        }
    }
}

pub struct WorkspaceCodec<Sent, Admitted>(PhantomData<fn() -> (Sent, Admitted)>);
impl<Sent, Admitted> Default for WorkspaceCodec<Sent, Admitted> {
    fn default() -> Self {
        Self(PhantomData)
    }
}
impl<Sent, Admitted> Codec for WorkspaceCodec<Sent, Admitted>
where
    Sent: prost::Message + Send + 'static,
    Admitted: AdmittedFrame,
{
    type Encode = Sent;
    type Decode = Admitted;
    type Encoder = tonic_prost::ProstEncoder<Sent>;
    type Decoder = RequestDecoder<Admitted>;
    fn encoder(&mut self) -> Self::Encoder {
        tonic_prost::ProstEncoder::new(Default::default())
    }
    fn decoder(&mut self) -> Self::Decoder {
        RequestDecoder(PhantomData)
    }
}
pub struct RequestDecoder<Admitted>(PhantomData<fn() -> Admitted>);
impl<Admitted: AdmittedFrame> Decoder for RequestDecoder<Admitted> {
    type Item = Admitted;
    type Error = Status;
    fn decode(&mut self, buffer: &mut DecodeBuf<'_>) -> Result<Option<Admitted>, Status> {
        let admitted = Admitted::admit(buffer.chunk())?;
        buffer.advance(buffer.remaining());
        Ok(Some(admitted))
    }
}

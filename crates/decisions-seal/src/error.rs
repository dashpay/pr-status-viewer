/// Why something could not be sealed or opened. None of these holds a key
/// or any of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SealError {
    /// Not a key of the kind that was asked for.
    #[error("this is not a key of the kind that is needed here")]
    BadKey,
    /// Sealing to nobody would lose the text.
    #[error("there is nobody to seal this to")]
    NoReaders,
    /// More than [`crate::MAX_READERS`].
    #[error("this has too many readers")]
    TooManyReaders,
    /// More than [`crate::MAX_TEXT_BYTES`].
    #[error("this text is too long to seal")]
    TooLong,
    /// The system gave no random numbers. Nothing was sealed.
    #[error("the system gave no random numbers, so nothing was sealed")]
    NoRandomness,
    /// Sealed in a way this version does not know.
    #[error("this was sealed by a newer version, which is needed to open it")]
    UnknownVersion,
    /// It was not sealed to this key.
    #[error("this was not sealed to this key")]
    NotForThisKey,
    /// It was changed, or belongs to another item, part or person.
    #[error("this sealed text is damaged, or is not the one it is shown as")]
    Damaged,
}

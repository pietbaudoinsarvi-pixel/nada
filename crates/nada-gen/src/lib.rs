//! Offline analysis and fitting, and blocking cloud sound generation for Nada.

mod analysis;
mod audio;
mod fit;
mod generation;
mod providers;

pub use analysis::{
    Analysis, AnalysisHints, Key, KeyCandidate, RootNote, SoundKind, TempoCandidate, analyse,
};
pub use audio::{Audio, SAMPLE_RATE};
pub use fit::{cut_loop, stretch_and_shift, trim};
pub use generation::{
    AudioProcessing, GeneratedSound, GenerationOptions, GenerationRequest, Provenance, Provider,
    Shape, api_key, config_path, generate, generate_at, setting,
};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod test_http;

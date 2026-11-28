//! Offline analysis and fitting, and blocking cloud sound generation for Nada.

mod analysis;
mod audio;
mod b64;
mod fit;
mod generation;
mod keys;
mod lyria;
mod providers;

pub use analysis::{
    Analysis, AnalysisHints, Key, KeyCandidate, RootNote, SoundKind, TempoCandidate, analyse,
};
pub use audio::{Audio, SAMPLE_RATE};
pub use fit::{cut_loop, parse_scale, scale_shift_semitones, stretch_and_shift, trim};
pub use generation::{
    AudioProcessing, FailedTake, GeneratedSound, GenerationOptions, GenerationOutcome,
    GenerationProgress, GenerationRequest, Provenance, Provider, ProviderEndpoints, Shape,
    generate, generate_at, generate_outcome, generate_to_dir, generate_with_endpoints,
};
pub use keys::{
    ANTHROPIC_API_KEY, ELEVENLABS_API_KEY, FAL_KEY, GEMINI_API_KEY, KNOWN_KEY_SPECS, KeySource,
    KeyStatus, KeyStore, OPENAI_API_KEY, STABILITY_API_KEY, api_key, config_path, setting,
};
pub use lyria::{LYRIA_MODEL, LYRIA_URL, lyria_scale};
pub use providers::{FAL_AUDIO_TO_AUDIO_MODEL, FAL_DEFAULT_MODEL};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod test_http;

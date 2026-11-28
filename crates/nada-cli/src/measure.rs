use crate::Session;
use nada_core::measure::Measurements;

pub(super) fn report(session: &Session) -> Result<(), String> {
    println!(
        "Stereo sample peak (dBFS), true peak (dBTP), gated integrated loudness (LUFS), crest factor (dB), side energy (% of mid + side), approximate mean band power (dBFS)."
    );
    println!("Tracks are isolated through sends, returns and master. Silence measures -inf dB.");
    println!(
        "source\tpeak_dBFS\ttrue_peak_dBTP\tloudness_LUFS\tcrest_dB\twidth_pct\t0-120Hz\t120-500Hz\t500-2000Hz\t2000-24000Hz"
    );
    let sources =
        std::iter::once(None).chain(session.project.order.iter().map(|name| Some(name.as_str())));
    for source in sources {
        let mut engine = session.engine(source)?;
        let metrics = Measurements::analyze(&mut engine);
        let label = source
            .map(|s| format!("tracks.{s}"))
            .unwrap_or_else(|| "mix".into());
        let [sub, low, mid, high] = metrics.band_power_dbfs;
        println!(
            "{label}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.1}\t{sub:.2}\t{low:.2}\t{mid:.2}\t{high:.2}",
            metrics.peak_dbfs,
            metrics.true_peak_db,
            metrics.loudness_lufs,
            metrics.crest_db,
            metrics.width_percent
        );
    }
    Ok(())
}

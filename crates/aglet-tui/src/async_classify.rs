use std::sync::mpsc;
use std::thread;

use aglet_core::classification::{
    append_classification_debug_log, BackgroundClassificationJob, ClassificationCandidate,
};
use aglet_core::model::ItemId;

/// Result of a background classification job.
pub(crate) struct ClassifyResult {
    pub item_id: ItemId,
    pub item_revision_hash: String,
    pub candidates: Vec<ClassificationCandidate>,
    pub debug_summaries: Vec<String>,
    pub error: Option<String>,
}

/// Manages a background thread for running expensive classification providers.
/// `default()` spawns the thread.
pub(crate) struct ClassificationWorker {
    job_tx: mpsc::Sender<BackgroundClassificationJob>,
    result_rx: mpsc::Receiver<ClassifyResult>,
    _handle: thread::JoinHandle<()>,
}

impl Default for ClassificationWorker {
    fn default() -> Self {
        let (job_tx, job_rx) = mpsc::channel::<BackgroundClassificationJob>();
        let (result_tx, result_rx) = mpsc::channel::<ClassifyResult>();

        let handle = thread::spawn(move || {
            while let Ok(job) = job_rx.recv() {
                let result = run_classification_job(&job);
                if result_tx.send(result).is_err() {
                    break;
                }
            }
        });

        Self {
            job_tx,
            result_rx,
            _handle: handle,
        }
    }
}

impl ClassificationWorker {
    pub fn submit(&self, job: BackgroundClassificationJob) -> bool {
        self.job_tx.send(job).is_ok()
    }

    pub fn try_recv(&self) -> Option<ClassifyResult> {
        self.result_rx.try_recv().ok()
    }
}

fn run_classification_job(job: &BackgroundClassificationJob) -> ClassifyResult {
    append_debug_log(
        job.debug,
        &format!(
            "background_classification: start item_id={} semantic_provider={:?} literal_mode={:?} semantic_mode={:?} semantic_candidates={}",
            job.item_id,
            job.config.semantic_provider,
            job.config.literal_mode,
            job.config.semantic_mode,
            job.request.semantic_candidate_categories.len()
        ),
    );
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.run()));

    let id = job.item_id;
    let (log, candidates, debug_summaries, error) = match result {
        Ok(Ok((candidates, debug_summaries))) => (
            format!(
                "background_classification: success item_id={id} candidates={} debug_summaries={debug_summaries:?}",
                candidates.len()
            ),
            candidates,
            debug_summaries,
            None,
        ),
        Ok(Err(e)) => (
            format!("background_classification: error item_id={id} error={e}"),
            vec![],
            vec![],
            Some(e.to_string()),
        ),
        Err(_panic) => (
            format!("background_classification: panic item_id={id} error=classification provider panicked"),
            vec![],
            vec![],
            Some("classification provider panicked".to_string()),
        ),
    };
    append_debug_log(job.debug, &log);
    ClassifyResult {
        item_id: job.item_id,
        item_revision_hash: job.item_revision_hash.clone(),
        candidates,
        debug_summaries,
        error,
    }
}

fn append_debug_log(enabled: bool, message: &str) {
    if enabled {
        append_classification_debug_log(message);
    }
}

use crate::*;

/// Literal classification modes in settings cycle order.
pub(crate) const LITERAL_MODES: [LiteralClassificationMode; 3] = [
    LiteralClassificationMode::Off,
    LiteralClassificationMode::AutoApply,
    LiteralClassificationMode::SuggestReview,
];

/// Semantic classification modes in settings cycle order.
pub(crate) const SEMANTIC_MODES: [SemanticClassificationMode; 2] = [
    SemanticClassificationMode::Off,
    SemanticClassificationMode::SuggestReview,
];

/// The entry after `current` in `all` (before it when not `forward`), wrapping.
pub(crate) fn cycle_value<T: Copy + PartialEq>(all: &[T], current: T, forward: bool) -> T {
    let index = all.iter().position(|value| *value == current).unwrap_or(0);
    all[next_index(index, all.len(), if forward { 1 } else { -1 })]
}

/// The literal mode at `index` in `LITERAL_MODES`; out of range means `AutoApply`.
pub(crate) fn literal_mode_from_index(index: usize) -> LiteralClassificationMode {
    LITERAL_MODES
        .get(index)
        .copied()
        .unwrap_or(LiteralClassificationMode::AutoApply)
}

pub(crate) fn literal_mode_label(mode: LiteralClassificationMode) -> &'static str {
    match mode {
        LiteralClassificationMode::Off => "Off",
        LiteralClassificationMode::AutoApply => "Auto-apply",
        LiteralClassificationMode::SuggestReview => "Suggest/Review",
    }
}

pub(crate) fn semantic_mode_label(mode: SemanticClassificationMode) -> &'static str {
    match mode {
        SemanticClassificationMode::Off => "Off",
        SemanticClassificationMode::SuggestReview => "Suggest/Review",
    }
}

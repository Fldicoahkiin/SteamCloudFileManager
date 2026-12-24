//! 引擎给用户看的文字用哪种语言。

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

/// 之后的错误和说明用英文；默认是中文。
pub fn use_english(english: bool) {
    ENGLISH.store(english, Ordering::Relaxed);
}

pub fn is_english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// `say!("中文 {x}", "English {x}")`：按当前语言选一句。
macro_rules! say {
    ($zh:literal, $en:literal) => {
        if crate::language::is_english() {
            format!($en)
        } else {
            format!($zh)
        }
    };
}
pub(crate) use say;

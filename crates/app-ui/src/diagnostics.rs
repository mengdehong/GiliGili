use std::{panic, sync::Arc};

use app_core::backup::LocalData;

use crate::preferences::Settings;

pub(crate) fn install_panic_hook(local: Arc<dyn LocalData<Settings>>) {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map_or_else(String::new, ToString::to_string);
        local.record_error("程序异常退出", &location);
        previous(info);
    }));
}

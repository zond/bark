//! The console's side of an update (`bark_parts::update`): an image is
//! staged on the external flash through `stage`, both flashes blocking,
//! and a console image keeps itself.

use core::cell::RefCell;

use bark_image::boot::{Shared, Stager};
use bark_parts::update as base;
use embassy_nrf::nvmc::Nvmc;
use embassy_sync::blocking_mutex::Mutex;

pub use base::{admit, commit, decimal, reboot_allowed, stage, Flash, Power, Refused};

/// The external flash, where an image is staged.
pub type External = Shared<bark_parts::ext_flash::Kept>;

/// The console's stager: both flashes blocking, the CPU its own.
pub type ConsoleStager = Stager<
    bark_image::boot::Blocking<'static, Nvmc<'static>>,
    bark_image::boot::Blocking<'static, Nvmc<'static>>,
    bark_image::boot::Blocking<'static, bark_parts::ext_flash::Kept>,
>;

/// The external flash, once.
pub fn external() -> &'static External {
    static EXTERNAL: static_cell::StaticCell<External> = static_cell::StaticCell::new();
    EXTERNAL.init(Mutex::new(RefCell::new(bark_parts::ext_flash::Kept)))
}

/// The console has started (`base::started`). It has no core to hear a
/// node with, so one on trial keeps itself; none comes over the mesh, as
/// no console gathers or serves an image.
pub fn started(flash: &Flash, loader: bool) {
    use bark_image::boot::Part;
    use bark_image::layout::STATE;
    use embassy_embedded_hal::adapter::BlockingAsync;
    match base::started(flash, loader).standing {
        base::Standing::Unconfirmed => return,
        base::Standing::Kept => {}
        base::Standing::OnTrial => {
            let state = BlockingAsync::new(Part::new(flash, STATE.start, STATE.len));
            match embassy_futures::block_on(bark_image::boot::confirm(state)) {
                Ok(_) => log::info!("update: version {} confirmed", base::BARK_IMAGE_VERSION),
                Err(e) => log::error!("update: confirming failed: {:?}", e),
            }
        }
    }
    base::kept();
}

/// Reset the chip, to let the loader swap, once the log has reached the
/// host.
pub async fn reboot() -> ! {
    base::reboot(&crate::LOGGER).await
}

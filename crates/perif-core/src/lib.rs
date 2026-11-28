// SPDX-License-Identifier: GPL-3.0-or-later

//! Device communication core for perif.
//!
//! Everything that talks to hardware lives here; frontends stay thin.

pub mod devices;
pub mod hid;
#[cfg(windows)]
pub mod hid_windows;
pub mod rapoo_vt3pro_max;

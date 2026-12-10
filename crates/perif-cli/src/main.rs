// SPDX-License-Identifier: GPL-3.0-or-later

use std::process::ExitCode;

use perif_core::devices::{self, identify};
use perif_core::hid::{HidApiEnumerator, HidEnumerator, HidInterface};
use perif_core::rapoo_vt3pro_max::{self, DpiSettings, ReportRate, Vt3ProMax};

const USAGE: &str = "\
Usage:
  perif list          Show recognised peripherals and their HID interfaces
  perif list --all    Show every HID interface on the system
  perif mouse dpi get Show the DPI stages of the Rapoo VT3 Pro Max
  perif mouse rate get
                      Show the report (polling) rate of the Rapoo VT3 Pro Max
  perif mouse dpi set <dpi>
                      Set the DPI of the active stage of the Rapoo VT3 Pro Max
  perif mouse rate set <hz>
                      Set the report rate of the Rapoo VT3 Pro Max
                      (125, 250, 500, 1000, 2000, 4000 or 8000)

Set PERIF_TRACE=1 to print every report exchanged with a device.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    let result = match args.as_slice() {
        ["list"] => list(false),
        ["list", "--all"] => list(true),
        ["mouse", "dpi", "get"] => with_mouse(|mouse| {
            print_dpi(&mouse.read_dpi()?);
            Ok(())
        }),
        ["mouse", "rate", "get"] => with_mouse(|mouse| {
            print_rate(&mouse.read_report_rate()?);
            Ok(())
        }),
        ["mouse", "rate", "set", value] => match value.parse::<u16>() {
            Ok(hz) => with_mouse(|mouse| {
                print_rate(&mouse.set_report_rate(hz)?);
                Ok(())
            }),
            Err(_) => Err(format!("`{value}` is not a report rate").into()),
        },
        ["mouse", "dpi", "set", value] => match value.parse::<u16>() {
            Ok(dpi) => with_mouse(|mouse| {
                print_dpi(&mouse.set_dpi(dpi)?);
                Ok(())
            }),
            Err(_) => Err(format!("`{value}` is not a DPI value").into()),
        },
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("perif: {e}");
            ExitCode::FAILURE
        }
    }
}

fn list(all: bool) -> Result<(), Box<dyn std::error::Error>> {
    let enumerator = HidApiEnumerator::new()?;

    let rows: Vec<(&str, HidInterface)> = if all {
        let mut interfaces = enumerator.enumerate()?;
        interfaces.sort_by_key(|i| {
            (
                i.vendor_id,
                i.product_id,
                i.interface_number,
                i.usage_page,
                i.usage,
            )
        });
        interfaces
            .into_iter()
            .map(|i| {
                let kind = identify(i.vendor_id, i.product_id).map_or("-", |d| d.kind.as_str());
                (kind, i)
            })
            .collect()
    } else {
        devices::detect(&enumerator)?
            .into_iter()
            .flat_map(|d| {
                let kind = d.known.kind.as_str();
                d.interfaces.into_iter().map(move |i| (kind, i))
            })
            .collect()
    };

    if rows.is_empty() {
        println!("No recognised peripherals found. Try `perif list --all`.");
        return Ok(());
    }
    print_table(&rows);
    Ok(())
}

fn print_table(rows: &[(&str, HidInterface)]) {
    let text = |s: &Option<String>| s.clone().unwrap_or_else(|| "-".to_owned());
    let width = |header: &str, field: fn(&HidInterface) -> &Option<String>| {
        rows.iter()
            .map(|(_, i)| text(field(i)).chars().count())
            .chain([header.len()])
            .max()
            .unwrap_or(0)
    };
    let mw = width("MANUFACTURER", |i| &i.manufacturer);
    let pw = width("PRODUCT", |i| &i.product);

    println!(
        "{:<8}  {:<4}  {:<4}  {:<mw$}  {:<pw$}  {:>5}  {:<10}  USAGE",
        "KIND", "VID", "PID", "MANUFACTURER", "PRODUCT", "IFACE", "USAGE PAGE"
    );
    for (kind, i) in rows {
        println!(
            "{:<8}  {:04X}  {:04X}  {:<mw$}  {:<pw$}  {:>5}  0x{:04X}      0x{:04X}",
            kind,
            i.vendor_id,
            i.product_id,
            text(&i.manufacturer),
            text(&i.product),
            i.interface_number,
            i.usage_page,
            i.usage,
        );
    }
}

fn with_mouse(
    run: impl FnOnce(&Vt3ProMax) -> Result<(), Box<dyn std::error::Error>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let enumerator = HidApiEnumerator::new()?;
    let interface = rapoo_vt3pro_max::find_config_interface(&enumerator)?
        .ok_or("Rapoo VT3 Pro Max dongle (24AE:1244) not found")?;
    let transport = open_transport(&interface)?;

    let trace = |label: &str, bytes: &[u8]| {
        let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
        eprintln!("{label:>5} {}", hex.join(" "));
    };
    let mut mouse = Vt3ProMax::new(&transport);
    if std::env::var_os("PERIF_TRACE").is_some_and(|v| !v.is_empty() && v != "0") {
        mouse = mouse.with_trace(&trace);
    }
    run(&mouse)
}

fn print_rate(rate: &ReportRate) {
    let block: Vec<String> = rate.block.iter().map(|b| format!("{b:02x}")).collect();
    match rate.hz() {
        Some(hz) => println!("Report rate: {hz} Hz"),
        None => println!("Report rate: unknown (code {:#04x})", rate.code()),
    }
    println!("  block 0x0880: {}", block.join(" "));
}

fn print_dpi(dpi: &DpiSettings) {
    match dpi.current() {
        Some((x, y)) if x == y => println!("Current DPI: {x}"),
        Some((x, y)) => println!("Current DPI: {x} (X) / {y} (Y)"),
        None => println!("Current DPI: unknown (active stage {})", dpi.active_stage),
    }
    for (i, (x, y)) in dpi.x.stages.iter().zip(&dpi.y.stages).enumerate() {
        let marker = if i == usize::from(dpi.active_stage) {
            "  <- active"
        } else {
            ""
        };
        if x == y {
            println!("  stage {}: {x}{marker}", i + 1);
        } else {
            println!("  stage {}: {x} (X) / {y} (Y){marker}", i + 1);
        }
    }
}

#[cfg(windows)]
fn open_transport(
    interface: &HidInterface,
) -> Result<perif_core::hid_windows::WindowsHidDevice, perif_core::hid::HidError> {
    perif_core::hid_windows::WindowsHidDevice::open(&interface.path)
}

#[cfg(not(windows))]
fn open_transport(
    _interface: &HidInterface,
) -> Result<std::convert::Infallible, Box<dyn std::error::Error>> {
    Err("device communication is only implemented on Windows for now".into())
}

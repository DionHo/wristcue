//! Slidecue Bluetooth probe: answers the one question everything else depends on – can this
//! PC, without admin rights, act as a Bluetooth LE peripheral that a phone or watch can
//! connect to?
//!
//! It prints what the adapter supports, registers the Slidecue service, advertises it and
//! logs every read, write and subscription. Whatever a client writes to rx comes back as a
//! notification on tx, so a generic BLE app (nRF Connect on the iPhone) can test the whole
//! round trip.

use std::io::{BufRead, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use wristcue_ble::{adapter_status, uuid_string, BleEvent, InfoValue, Peripheral, ServiceSpec};

const SPEC: ServiceSpec = ServiceSpec {
    service: 0xD5B8E34B_30D4_4B2F_ADD0_6EC11AEC7513,
    short_service: Some(0x0000D5B8_0000_1000_8000_00805F9B34FB),
    info: 0xD5B8E34C_30D4_4B2F_ADD0_6EC11AEC7513,
    rx: 0xD5B8E34D_30D4_4B2F_ADD0_6EC11AEC7513,
    tx: 0xD5B8E34E_30D4_4B2F_ADD0_6EC11AEC7513,
    local_name: Some("Slidecue probe"),
    diagnostic: true,
};

fn main() {
    println!("Slidecue Bluetooth probe {}", env!("CARGO_PKG_VERSION"));
    println!("Runs without admin rights. Close the window or press Enter to stop.\n");
    let started = Instant::now();
    let code = run(started);
    println!("\nPress Enter to close.");
    let _ = std::io::stdin().lock().read_line(&mut String::new());
    std::process::exit(code);
}

fn run(started: Instant) -> i32 {
    if let Some(version) = windows_version() {
        println!("System:           {version}");
    }
    match adapter_status() {
        Ok(status) => {
            println!("Adapter:          {} ({})", if status.name.is_empty() { "?" } else { &status.name }, status.address);
            println!("Bluetooth LE:     {}", yes_no(status.low_energy));
            println!("Peripheral role:  {}", yes_no(status.peripheral_role));
            println!("Switched on:      {}", yes_no(status.powered));
            if !status.peripheral_role {
                println!("\nRESULT: This adapter cannot act as a Bluetooth LE peripheral.");
                println!("Slidecue needs that role. A USB Bluetooth 5 adapter may help.");
                return 2;
            }
        }
        Err(e) => {
            println!("RESULT: {e}");
            return 2;
        }
    }

    if let Some(result) = wristcue_ble::publisher_test() {
        println!("Plain advertising (not connectable, other API): {result}");
    }

    println!("\nService:          {}", uuid_string(SPEC.service));
    if let Some(short) = SPEC.short_service {
        println!("  fallback:       {} (16-bit form, for drivers that refuse the long one)", uuid_string(short));
    }
    println!("  info (read):    {}", uuid_string(SPEC.info));
    println!("  rx (write):     {}", uuid_string(SPEC.rx));
    println!("  tx (notify):    {}", uuid_string(SPEC.tx));

    let mut info = vec![1u8, 0x01];
    info.extend_from_slice(&[0u8; 8]);
    let name = b"Slidecue probe";
    info.push(name.len() as u8);
    info.extend_from_slice(name);

    let (events_tx, events) = mpsc::channel();
    let peripheral = match Peripheral::start(SPEC, InfoValue::new(info), events_tx) {
        Ok(p) => p,
        Err(e) => {
            println!("\nRESULT: could not start the GATT server: {e}");
            return 3;
        }
    };
    println!("\nGATT server registered. Waiting for clients …");
    println!("The probe first tries every way to advertise for a few seconds each and lists");
    println!("how each fared (about half a minute), then keeps the first one that worked.");
    println!("Test: nRF Connect › Scanner › the PC with service D5B8E34B-… or D5B8 › Connect › read info,");
    println!("subscribe to tx, write some bytes to rx: they come back as a notification.\n");

    let (stop_tx, stop) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = std::io::stdin().lock().read_line(&mut String::new());
        let _ = stop_tx.send(());
    });

    loop {
        if stop.try_recv().is_ok() {
            break;
        }
        match events.recv_timeout(Duration::from_millis(200)) {
            Ok(event) => {
                let t = started.elapsed().as_secs_f32();
                match event {
                    BleEvent::Write { client, data, mtu } => {
                        println!("[{t:7.1}s] write from {client} (MTU {mtu:?}): {}  \"{}\"", hex(&data), ascii(&data));
                        peripheral.notify(&client, &data);
                        println!("[{t:7.1}s] echoed as notification (limit {:?})", peripheral.notify_limit(&client));
                    }
                    BleEvent::Log(text) => println!("[{t:7.1}s] {text}"),
                    other => println!("[{t:7.1}s] {other:?}"),
                }
                let _ = std::io::stdout().flush();
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(peripheral);
    println!("Stopped.");
    0
}

/// "Microsoft Windows [Version 10.0.26100.2314]": the build matters for Bluetooth bugs.
fn windows_version() -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let out = std::process::Command::new("cmd").args(["/c", "ver"]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn yes_no(v: bool) -> &'static str {
    if v {
        "yes"
    } else {
        "NO"
    }
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

fn ascii(data: &[u8]) -> String {
    data.iter().map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '.' }).collect()
}

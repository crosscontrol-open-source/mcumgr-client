// Copyright © 2023-2024 Vouch.io LLC

use anyhow;
use clap::{Parser, Subcommand};
use indicatif::{ProgressBar, ProgressStyle};
use log::{error, info, LevelFilter};
use simplelog::{ColorChoice, Config, SimpleLogger, TermLogger, TerminalMode};
use std::path::PathBuf;
use std::process;

use mcumgr_client::*;

/// Macro to execute commands on any transport type
macro_rules! execute_command {
    ($transport:expr, $command:expr) => {
        (|| -> anyhow::Result<()> {
            match $command {
                Commands::List => {
                    let v = list($transport)?;
                    print!("response: {}", serde_json::to_string_pretty(&v)?);
                },
                Commands::Reset => reset($transport)?,
                Commands::Upload { filename, slot } => {
                    let pb = ProgressBar::new(1 as u64);
                    pb.set_style(ProgressStyle::default_bar()
                        .template("{spinner:.green} [{elapsed_precise}] [{wide_bar:.cyan/blue}] {bytes}/{total_bytes} ({eta})")
                        .unwrap().progress_chars("=> "));
                    
                    upload($transport, filename, *slot, Some(|offset, total| {
                        if let Some(l) = pb.length() {
                            if l != total {
                                pb.set_length(total as u64)
                            }
                        }
                        pb.set_position(offset as u64);
                        if offset >= total {
                            pb.finish_with_message("upload complete");
                        }
                    }))?;
                },
                Commands::Test { hash, confirm } => {
                    test($transport, hex::decode(hash)?, *confirm)?;
                },
                Commands::Erase { slot } => erase($transport, *slot)?,
            }
            Ok(())
        })()
    };
}

#[derive(Parser)]
#[command(author, version, about, long_about = None)]
struct Cli {
    /// Device path: /dev/ttyUSB0 (Linux), /dev/cu.usbmodem* (macOS), COM3 (Windows)
    /// For I2C: /dev/i2c-1 (Linux only, auto-detects transport)
    #[arg(short, long, default_value = "")]
    device: String,

    /// Force I2C transport (auto-detected if device is /dev/i2c*)
    #[arg(long)]
    i2c: bool,

    /// I2C target address in hex (e.g., 0x60) for I2C transport
    #[arg(long, default_value_t = 0x60)]
    i2c_address: u16,

    /// verbose mode
    #[arg(short, long)]
    verbose: bool,

    /// initial timeout in seconds
    #[arg(short = 't', long = "initial_timeout", default_value_t = 60)]
    initial_timeout_s: u32,

    /// subsequent timeout in msec
    #[arg(short = 'u', long = "subsequent_timeout", default_value_t = 200)]
    subsequent_timeout_ms: u32,

    // number of retries per packet
    #[arg(long, default_value_t = 4)]
    nb_retry: u32,

    /// maximum length per line
    #[arg(short, long, default_value_t = 128)]
    linelength: usize,

    /// maximum length per request
    #[arg(short, long, default_value_t = 512)]
    mtu: usize,

    /// baudrate
    #[arg(short, long, default_value_t = 115_200)]
    baudrate: u32,

    #[command(subcommand)]
    command: Commands,
}



#[derive(Subcommand)]
enum Commands {
    /// list slots on the device
    List,

    /// reset the device
    Reset,

    /// upload a file to the device
    Upload {
        filename: PathBuf,

        /// slot number
        #[arg(short, long, default_value_t = 1)]
        slot: u8,
    },

    Test {
        hash: String,
        #[arg(short, long)]
        confirm: Option<bool>,
    },
    Erase {
        #[arg(short, long)]
        slot: Option<u32>,
    },
}

fn main() {
    // show program name, version and copyright
    let name = env!("CARGO_PKG_NAME");
    let version = env!("CARGO_PKG_VERSION");
    println!("{} {}, Copyright © 2024 Vouch.io LLC", name, version);
    println!("");

    // parse command line arguments
    let mut cli = Cli::parse();

    // initialize the logger with the desired level filter based on the verbose flag
    let level_filter = if cli.verbose {
        LevelFilter::Debug
    } else {
        LevelFilter::Info
    };
    TermLogger::init(
        level_filter,
        Config::default(),
        TerminalMode::Mixed,
        ColorChoice::Auto,
    )
    .unwrap_or_else(|_| SimpleLogger::init(LevelFilter::Info, Default::default()).unwrap());

    // if no device is specified, try to auto detect it
    if cli.device.is_empty() {
        // Scan for serial ports
        let (serial_devices, bootloaders) = scan_serial_devices();

        // Scan for I2C devices
        let i2c_devices = scan_i2c_devices();

        // Prefer bootloader devices, then I2C, then any serial port
        if bootloaders.len() == 1 {
            cli.device = bootloaders[0].clone();
            info!("One bootloader device found, setting device to: {}", cli.device);
        } else if i2c_devices.len() == 1 && bootloaders.is_empty() {
            cli.device = i2c_devices[0].clone();
            cli.i2c = true;
            info!("One I2C device found, setting device to: {}", cli.device);
        } else if serial_devices.len() == 1 && i2c_devices.is_empty() {
            cli.device = serial_devices[0].clone();
            info!("Only one serial port found, setting device to: {}", cli.device);
        } else if bootloaders.is_empty() && serial_devices.is_empty() && i2c_devices.is_empty() {
            error!("No serial or I2C devices found.");
            process::exit(1);
        } else {
            // Multiple devices found
            error!("Multiple devices found, please specify one:");

            if !serial_devices.is_empty() {
                println!("\nSerial ports:");
                for p in &serial_devices {
                    println!("  {}", p);
                }
            }

            if !i2c_devices.is_empty() {
                println!("\nI2C devices (address 0x{:02x}):", cli.i2c_address);
                for dev in &i2c_devices {
                    println!("  {}", dev);
                }
            }

            println!("\nUsage: -d <device>");
            process::exit(1);
        }
    }

    // Auto-detect transport type based on device path if not already set
    let device_lower = cli.device.to_lowercase();
    if !cli.i2c && device_lower.starts_with("/dev/i2c") {
        info!("Auto-detected I2C device: {}", cli.device);
        cli.i2c = true;
    } else if !cli.i2c && (
        device_lower.contains("/dev/tty") ||   // Linux: /dev/ttyUSB0, /dev/ttyACM0
        device_lower.contains("/dev/cu") ||    // macOS: /dev/cu.usbmodem
        device_lower.starts_with("com")        // Windows: COM1, COM2, etc.
    ) {
        info!("Auto-detected serial device: {}", cli.device);
    }

    // Validate device is set
    if cli.device.is_empty() {
        error!("No device specified. Use -d <device>");
        process::exit(1);
    }

    // Execute command based on transport type
    let result = if cli.i2c {
        // I2C transport
        info!("Using I2C transport at {} address 0x{:02x}", cli.device, cli.i2c_address);
        let specs = I2CSpecs::from_args(
            cli.device.clone(),
            cli.i2c_address,
            cli.initial_timeout_s,
            cli.subsequent_timeout_ms,
            cli.nb_retry,
            cli.linelength,
            cli.mtu,
        );
        let mut transport = match I2CTransport::new(specs) {
            Ok(t) => t,
            Err(e) => {
                error!("Failed to initialize I2C transport: {}", e);
                process::exit(1);
            }
        };
        execute_command!(&mut transport, &cli.command)
    } else {
        // Serial transport (default)
        let specs = SerialSpecs::from_args(
            cli.device.clone(),
            cli.initial_timeout_s,
            cli.subsequent_timeout_ms,
            cli.nb_retry,
            cli.linelength,
            cli.mtu,
            cli.baudrate,
        );
        let mut transport = match SerialTransport::new(specs) {
            Ok(t) => t,
            Err(e) => {
                error!("Failed to initialize serial transport: {}", e);
                process::exit(1);
            }
        };
        execute_command!(&mut transport, &cli.command)
    };

    // show error, if failed
    if let Err(e) = result {
        error!("Error: {}", e);
        process::exit(1);
    }
}

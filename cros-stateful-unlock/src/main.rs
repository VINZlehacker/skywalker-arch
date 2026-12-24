use aes::Aes256;
use anyhow::{bail, ensure, Context as AnyhowContext, Result};
use cbc::cipher::{block_padding::Pkcs7, BlockModeDecrypt, KeyIvInit};
use hkdf::Hkdf;
use sha2::{Digest, Sha256, Sha512};
use std::fs::{OpenOptions, metadata, symlink_metadata, read, read_dir, read_to_string};
use std::path::Path;
use std::io::{Error, ErrorKind::NotFound};
use std::os::{fd::AsRawFd, unix::fs::{FileTypeExt, MetadataExt}};
use std::ptr;
use std::str::FromStr;
use std::fmt::Write;
use std::thread;
use std::time::{Duration, Instant};
use std::mem::size_of;
use tss_esapi::handles::{NvIndexHandle, NvIndexTpmHandle, TpmHandle};
use tss_esapi::interface_types::{resource_handles::NvAuth, session_handles::AuthSession};
use tss_esapi::{Context, TctiNameConf, structures::Auth};
use zeroize::Zeroizing;
use libc::{c_char, c_ulong, c_void, ioctl, geteuid};

const TPM_DEVICES: &[&str] = &[ "/dev/tpmrm0", "/dev/tpm0" ];
const ENCRYPTED_KEY_FILE: &str = "/run/crosmetadata/encrypted.key";
const STATE_PARTITION: &str = "/dev/mmcblk0p1"; // TODO: autodetect storage
const DM_CONTROL: &str = "/dev/mapper/control";
const DM_NAME: &str = "cros-stateful";

const TPM2_HT_NV_INDEX: u32 = 0x100_0000;
const CHROMEOS_ENCSTATEFUL_INDEX: u32 = 0x80_0005;
const TPM2_ENCSTATEFUL_SIZE: usize = 40;
const TPM2_NV_MAGIC: u32 = 0x5450_4d32;
const TPM2_NV_VERSION: u32 = 1;
const CHROMEOS_DM_KEY_INFO: &[u8] = b"defaultkey_encrypted";

const DM_VERSION_CMD: u8 = 0;
const DM_DEV_CREATE_CMD: u8 = 3;
const DM_DEV_REMOVE_CMD: u8 = 4;
const DM_DEV_SUSPEND_CMD: u8 = 6;
const DM_TABLE_LOAD_CMD: u8 = 9;
const DM_IOCTL_TYPE: u64 = 0xfd;
const DM_IOCTL_READ_WRITE: u64 = 3; // IOC_READ | IOC_WRITE
const DM_IOCTL_MAJOR_VERSION: u32 = 4;

#[repr(C)]
#[derive(Clone)]
struct DmIoctl {
    version: [u32; 3],
    data_size: u32,
    data_start: u32,
    target_count: u32,
    open_count: u32,
    flags: u32,
    event_nr: u32,
    dev: u64,
    name: [c_char; 128],
    uuid: [c_char; 129],
    data: [c_char; 7],
}

#[repr(C)]
#[derive(Clone)]
struct DmTargetSpec {
    sector_start: u64,
    length: u64,
    status: i32,
    next: u32,
    target_type: [libc::c_char; 16],
}

const _: [(); 312] = [(); size_of::<DmIoctl>()];
const _: [(); 40] = [(); size_of::<DmTargetSpec>()];

fn dm_iowr(command: u8) -> c_ulong {
    ((DM_IOCTL_READ_WRITE << 30) | ((size_of::<DmIoctl>() as u64) << 16) | (DM_IOCTL_TYPE << 8) | command as u64) as libc::c_ulong
}

fn dm_header(version: [u32; 3], name: &str) -> Result<DmIoctl> {
    ensure!(name.len() < 128, "Device Mapper name should be less thant 128 bytes!");
    let mut header = DmIoctl {
        version,
        data_size: size_of::<DmIoctl>() as u32,
        data_start: 0,
        target_count: 0,
        open_count: 0,
        flags: 0,
        event_nr: 0,
        dev: 0,
        name: [0; 128],
        uuid: [0; 129],
        data: [0; 7],
    };
    for (dst, &src) in header.name.iter_mut().zip(name.as_bytes()) {
        *dst = src as c_char;
    }
    Ok(header)
}

unsafe fn dm_ioctl<T>(fd: i32, command: u8, arg: *mut T, what: &str) -> Result<()> {
    if unsafe { ioctl(fd, dm_iowr(command), arg.cast::<c_void>()) } < 0 {
        Err(Error::last_os_error()).with_context(|| what.to_string())
    } else {
        Ok(())
    }
}

fn read_system_key() -> Result<Zeroizing<[u8; 32]>> {
    let tpm_path = TPM_DEVICES.iter().find(|path| Path::new(path).exists()).ok_or(Error::new(NotFound, "No TPM device found"))?;
    let tcti_conf = TctiNameConf::from_str(&format!("device:{tpm_path}")).context("Invalid TPM TCTI device configuration")?;
    let mut context = Context::new(tcti_conf).context("Unable to initialize TPM TSS context")?;
    let tpm_index = NvIndexTpmHandle::new(TPM2_HT_NV_INDEX | CHROMEOS_ENCSTATEFUL_INDEX).context("Invalid ChromeOS encstateful TPM handle")?;
    let object_handle = context.tr_from_tpm_public(TpmHandle::NvIndex(tpm_index)).context("ChromeOS encstateful NV index is not readable from the TPM")?;
    let nv_index = NvIndexHandle::try_from(object_handle).context("TPM returned a non-NV handle for encstateful index")?;
    context.tr_set_auth(nv_index.into(), Auth::default()).context("Unable to set empty autorization for encstateful NV index")?;
    let (public, _) = context.nv_read_public(nv_index).context("Unable to read ChromeOS encstateful NV public area")?;
    ensure!(public.data_size() == TPM2_ENCSTATEFUL_SIZE, "Unexpected ChromeOS encstateful NV size: {} (expected {})", public.data_size(), TPM2_ENCSTATEFUL_SIZE);
    let attrs = public.attributes();
    ensure!(
        attrs.auth_write() &&
        attrs.auth_read() &&
        attrs.write_define() &&
        attrs.read_stclear() &&
        !attrs.pp_write() &&
        !attrs.owner_write() &&
        !attrs.policy_write() &&
        !attrs.policy_delete() &&
        !attrs.write_all() &&
        !attrs.write_stclear() &&
        !attrs.global_lock() &&
        !attrs.pp_read() &&
        !attrs.owner_read() &&
        !attrs.policy_read() &&
        !attrs.no_da() &&
        !attrs.orderly() &&
        !attrs.clear_stclear() &&
        !attrs.platform_create()
    , "ChromeOS encstateful NV attributes do not match with the expected TPM2 layout");
    let nv_data = context.execute_with_session(Some(AuthSession::Password), |ctx| ctx.nv_read(NvAuth::NvIndex(nv_index), nv_index, TPM2_ENCSTATEFUL_SIZE as u16, 0)).context("TPM2_NV_READ failed for ChromeOS encstateful index")?;
    ensure!(nv_data.value().len() == TPM2_ENCSTATEFUL_SIZE, "TPM returned an invalid encstateful record length");
    let bytes = nv_data.value();
    let magic = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    ensure!(magic == TPM2_NV_MAGIC, "ChromeOS encstateful NV magic does not match");
    let version_flags = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    ensure!(version_flags & 0xff == TPM2_NV_VERSION, "Unsupported ChromeOS encstateful NV version: {}", version_flags & 0xff);
    let digest = Sha256::digest(&bytes[8..40]);
    let mut system_key = Zeroizing::new([0u8; 32]);
    system_key.copy_from_slice(&digest);
    Ok(system_key)
}

fn decrypt_stateful_key(system_key: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>> {
    let metadata = symlink_metadata(ENCRYPTED_KEY_FILE).with_context(|| format!("Unable to stat {ENCRYPTED_KEY_FILE}; is POWERWASH-DATA mounted?"))?;
    ensure!(metadata.file_type().is_file(), "encrypted.key is not a regular file");
    ensure!(metadata.len() == 48, "encrypted.key han an unexpected length ({} bytes; expected 48)", metadata.len());
    let mut ciphertext = Zeroizing::new(read(ENCRYPTED_KEY_FILE).context("Unable to read ChromeOS encrypted.key")?);
    ensure!(ciphertext.len() == 48, "encrypted.key changed while being read");
    let decryptor = cbc::Decryptor::<Aes256>::new_from_slices(system_key, &[0u8; 16]).map_err(|_| anyhow::anyhow!("Invalid AES-256-CBC key"))?;
    let plaintext = decryptor.decrypt_padded::<Pkcs7>(&mut ciphertext[..]).map_err(|_| anyhow::anyhow!("encrypted.key could not be decrypted (wrong TPM key or damaged file)"))?;
    ensure!(plaintext.len() == 32, "Decrypted STATE key has unexpected length: {} bytes", plaintext.len());
    let mut encryption_key = Zeroizing::new([0u8; 32]);
    encryption_key.copy_from_slice(plaintext);
    Ok(encryption_key)
}

fn derive_dm_key(encryption_key: &[u8; 32]) -> Result<Zeroizing<[u8; 64]>> {
    let hkdf = Hkdf::<Sha512>::new(None, encryption_key);
    let mut dm_key = Zeroizing::new([0u8; 64]);
    hkdf.expand(CHROMEOS_DM_KEY_INFO, &mut dm_key[..]).map_err(|_| anyhow::anyhow!("HKDF-SHA256 expansion failed"))?;
    Ok(dm_key)
}

fn linux_major(dev: u64) -> u32 {
    (((dev >> 8) & 0xfff) | ((dev >> 32) & 0xffff_f000)) as u32
}

fn linux_minor(dev: u64) -> u32 {
    ((dev & 0xff) | ((dev >> 12) & 0xffff_ff00)) as u32
}

fn get_backing_device_geometry() -> Result<(u32, u32, u64)> {
    let part_metadata = metadata(STATE_PARTITION).with_context(|| format!("Unable to stat backing partition {STATE_PARTITION}"))?;
    ensure!(part_metadata.file_type().is_block_device(), "{STATE_PARTITION} is not a block device");
    let dev = part_metadata.rdev();
    let major = linux_major(dev);
    let minor = linux_minor(dev);
    let holder_path = format!("/sys/dev/block/{major}:{minor}/holders");
    let mut holders = read_dir(&holder_path).with_context(|| format!("Unable to inspect backing-device holders at {holder_path}"))?;
    ensure!(holders.next().is_none(), "STATE partition already has a block-device holder; refusing a second mapping");
    let size_path = format!("/sys/dev/block/{major}:{minor}/size");
    let sectors_count: u64 = read_to_string(&size_path).with_context(|| format!("Unable to read {size_path}"))?.trim().parse().with_context(|| format!("Invalid sector count in {size_path}"))?;
    ensure!(sectors_count > 0, "Backing partition report zero sectors");
    Ok((major, minor, sectors_count))
}

fn key_to_hex(key: &[u8; 64]) -> Zeroizing<String> {
    let mut out = String::with_capacity(128);
    for byte in key {
        write!(&mut out, "{byte:02x}").unwrap();
    }
    Zeroizing::new(out)
}

fn align8(value: usize) -> Result<usize> {
    value.checked_add(7).map(|v| v & !7).context("Device mapper size overflow")
}

fn load_dm_table(fd: i32, version: [u32; 3], dm_name: &str, sectors_count: u64, params: &[u8]) -> Result<()> {
    let spec_offset = align8(size_of::<DmIoctl>())?;
    let params_offset = spec_offset + align8(size_of::<DmTargetSpec>())?;
    let total_size = align8(params_offset + params.len() + 1)?;
    ensure!(total_size <= u32::MAX as usize, "Device Mapper table buffer is too large");
    let word_count = total_size.div_ceil(size_of::<u64>());
    let mut storage = Zeroizing::new(vec![0u64; word_count]);
    let buffer = storage.as_mut_ptr().cast::<u8>();
    let mut header = dm_header(version, dm_name)?;
    header.data_size = total_size as u32;
    header.data_start = spec_offset as u32;
    header.target_count = 1;
    let mut target_type = [0 as c_char; 16];
    for (dst, &src) in target_type.iter_mut().zip(b"default-key") {
        *dst = src as c_char;
    }
    let target = DmTargetSpec {
        sector_start: 0,
        length: sectors_count,
        status: 0,
        next: 0,
        target_type,
    };
    unsafe {
        ptr::write(buffer.cast::<DmIoctl>(), header);
        ptr::write(buffer.add(spec_offset).cast::<DmTargetSpec>(), target);
        ptr::copy_nonoverlapping(params.as_ptr(), buffer.add(params_offset), params.len());
        *buffer.add(params_offset + params.len()) = 0;
        println!("{:#x?}", &**storage);
        dm_ioctl(fd, DM_TABLE_LOAD_CMD, buffer.cast::<DmIoctl>(), "DM_TABLE_LOAD failed")?;
    }
    Ok(())
}

fn remove_dm_device(fd: i32, version: [u32; 3], name: &str) -> Result<()> {
    let mut header = dm_header(version, name).unwrap();
    unsafe { dm_ioctl(fd, DM_DEV_REMOVE_CMD, &mut header, "DM_DEV_REMOVE cleanup failed") }
}

fn wait_for_dm_node() -> Result<()> {
    let path = Path::new("/dev/mapper").join(DM_NAME);
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if metadata(&path).is_ok() {
            return Ok(())
        }
        thread::sleep(Duration::from_millis(25));
    }
    bail!("Device Mapper table is active, but {} did not appear; check that systemd-udevd is running and has DM rules", path.display())
}

fn create_default_key_mapping(dm_key: &[u8; 64], major: u32, minor: u32, sectors_count: u64) -> Result<()> {
    let control = OpenOptions::new().read(true).write(true).open(DM_CONTROL).with_context(|| format!("Unable to open {DM_CONTROL}; is CONFIG_CLK_DEV_DM enabled?"))?;
    let fd = control.as_raw_fd();
    let mut version_header = dm_header([DM_IOCTL_MAJOR_VERSION, 0, 0], "")?;
    unsafe { dm_ioctl(fd, DM_VERSION_CMD, &mut version_header, "DM_VERSION ioctl failed")? };
    ensure!(version_header.version[0] == DM_IOCTL_MAJOR_VERSION, "Unsupported Device Mapper ioctl major version: {}", version_header.version[0]);
    let version = version_header.version;
    let mut create = dm_header(version, DM_NAME)?;
    unsafe { dm_ioctl(fd, DM_DEV_CREATE_CMD, &mut create, "DM_DEV_CREATE failed")? };
    let key_hex = key_to_hex(dm_key);
    let params = Zeroizing::new(format!("aes-xts-plain64 {} 0 {major}:{minor} 0 1 allow_discards", &*key_hex));
    let activation = (|| -> Result<()> {
        load_dm_table(fd, version, DM_NAME, sectors_count, params.as_bytes())?;
        let mut resume = dm_header(version, DM_NAME)?;
        unsafe { dm_ioctl(fd, DM_DEV_SUSPEND_CMD, &mut resume, "DM_DEV_SUSPEND/resume failed")? };
        Ok(())
    })();
    if let Err(error) = activation {
        let _ = remove_dm_device(fd, version, DM_NAME);
        Err(error)
    } else {
        wait_for_dm_node()?;
        Ok(())
    }
}

fn main() -> Result<()> {
    ensure!(unsafe { geteuid() } == 0, "Must be run as root");
    let (major, minor, sectors_count) = get_backing_device_geometry()?;
    eprintln!("Backing STATE device: {major}:{minor}, {sectors_count} sectors");
    let system_key = read_system_key()?;
    eprintln!("Read ChromeOS TPM2 encstateful material");
    let encryption_key = decrypt_stateful_key(&system_key)?;
    let dm_key = derive_dm_key(&encryption_key)?;
    create_default_key_mapping(&dm_key, major, minor, sectors_count)?;
    eprintln!("Created /dev/mapper/{DM_NAME}");
    Ok(())
}

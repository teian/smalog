//! Spot-response record decoding, informed by the LRI handling in SBFspot's
//! `getInverterData` without claiming byte-for-byte equivalence.

use tracing::trace;

use crate::smadata2::commands::{lri, DT_STATUS, DT_STRING};
use crate::smadata2::inverter::{InverterData, NAN_S32, NAN_S64, NAN_U32, NAN_U64};
use crate::speedwire::packet::{get_long, get_longlong, get_ulong, Datagram, REC_START};

/// Record size from the response header:
/// `4 * (longWords − 9) / (last − first + 1)`; observed 16 / 28 / 40.
pub fn record_size(d: &Datagram) -> Option<usize> {
    if d.buf.len() < REC_START {
        return None;
    }
    let longwords = d.buf[18] as u32;
    let first = get_ulong(d.buf, 46);
    let last = get_ulong(d.buf, 50);
    let nrec = last.wrapping_sub(first).wrapping_add(1);
    if nrec == 0 || longwords < 9 {
        return None;
    }
    let size = (4 * (longwords - 9) / nrec) as usize;
    if size == 0 {
        None
    } else {
        Some(size)
    }
}

/// 64-bit counter with NaN coercion (recordsize 16).
fn value64(rec: &[u8]) -> i64 {
    let v = get_longlong(rec, 8);
    if v == NAN_S64 || v as u64 == NAN_U64 {
        0
    } else {
        v
    }
}

/// 32-bit value at +16 with NaN coercion (recordsize 28/40).
fn value32(rec: &[u8]) -> i32 {
    let v = get_long(rec, 16);
    if v == NAN_S32 || v as u32 == NAN_U32 {
        0
    } else {
        v
    }
}

/// Attribute record: scan dwords +8..+36, tag = low 24 bits, end marker
/// 0xFFFFFE, "active" when high byte == 1. Returns the first active tag.
fn attribute(rec: &[u8]) -> Option<u32> {
    let mut idx = 8;
    while idx < 40 && idx + 4 <= rec.len() {
        let attr = get_ulong(rec, idx);
        let tag = attr & 0x00FF_FFFF;
        if tag == 0xFF_FFFE {
            break;
        }
        if (attr >> 24) == 1 {
            return Some(tag);
        }
        idx += 4;
    }
    None
}

/// String record: chars at +8, strnlen-bounded (fix #506).
fn string_value(rec: &[u8]) -> Option<String> {
    let bytes = &rec[8..];
    let len = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8(bytes[..len].to_vec()).ok()
}

/// Decode all records of one (fragment) response into `inv`.
pub fn decode_spot_records(d: &Datagram, inv: &mut InverterData) {
    for record in spot_records(d) {
        decode_record(record, record.len(), inv);
    }
}

fn spot_records<'a>(d: &Datagram<'a>) -> impl Iterator<Item = &'a [u8]> {
    let records = d.records();
    record_size(d)
        .filter(|size| *size >= 16)
        .into_iter()
        .flat_map(move |size| records.chunks_exact(size))
}

pub(crate) fn spot_readings<'a>(d: &Datagram<'a>) -> impl Iterator<Item = String> + 'a {
    spot_records(d)
        .filter(|record| matches!(record.len(), 16 | 28 | 40))
        .filter_map(format_reading)
}

fn format_reading(record: &[u8]) -> Option<String> {
    let code = get_ulong(record, 0);
    let code_lri = code & 0x00FF_FF00;
    let channel = code & 0xff;
    let (label, unit, scale) = match code_lri {
        lri::GRID_MS_TOT_W => ("AC total power", "W", 1),
        lri::GRID_MS_WPHS_A => ("AC power L1", "W", 1),
        lri::GRID_MS_WPHS_B => ("AC power L2", "W", 1),
        lri::GRID_MS_WPHS_C => ("AC power L3", "W", 1),
        lri::GRID_MS_PH_VPHS_A => ("AC voltage L1", "V", 100),
        lri::GRID_MS_PH_VPHS_B => ("AC voltage L2", "V", 100),
        lri::GRID_MS_PH_VPHS_C => ("AC voltage L3", "V", 100),
        lri::GRID_MS_APHS_A | lri::GRID_MS_APHS_A_1 => ("AC current L1", "A", 100),
        lri::GRID_MS_APHS_B | lri::GRID_MS_APHS_B_1 => ("AC current L2", "A", 100),
        lri::GRID_MS_APHS_C | lri::GRID_MS_APHS_C_1 => ("AC current L3", "A", 100),
        lri::GRID_MS_HZ => ("Grid frequency", "Hz", 100),
        lri::DC_MS_WATT => ("DC power", "W", 1),
        lri::DC_MS_VOL => ("DC voltage", "V", 100),
        lri::DC_MS_AMP => ("DC current", "A", 100),
        lri::METERING_TOT_WH_OUT => ("Total yield", "Wh", 1),
        lri::METERING_DY_WH_OUT => ("Daily yield", "Wh", 1),
        lri::METERING_TOT_OP_TMS => ("Operating time", "s", 1),
        lri::METERING_TOT_FEED_TMS => ("Feed-in time", "s", 1),
        lri::METERING_GRID_MS_TOT_W_OUT => ("Grid export power", "W", 1),
        lri::METERING_GRID_MS_TOT_W_IN => ("Grid import power", "W", 1),
        lri::METERING_CSMP_TOT_WH_IN => ("Total consumption", "Wh", 1),
        lri::METERING_CSMP_TOT_W_IN => ("Consumption power", "W", 1),
        lri::COOLSYS_TMP_NOM => ("Inverter temperature", "°C", 100),
        lri::BAT_CHA_STT => ("Battery charge", "%", 1),
        lri::BAT_VOL => ("Battery voltage", "V", 100),
        lri::BAT_AMP => ("Battery current", "A", 1000),
        lri::BAT_TMP_VAL => ("Battery temperature", "°C", 10),
        lri::BAT_DIAG_CAPAC_THRP_CNT => ("Battery cycles", "", 1),
        lri::BAT_DIAG_TOT_AH_IN => ("Battery charge total", "Ah", 1),
        lri::BAT_DIAG_TOT_AH_OUT => ("Battery discharge total", "Ah", 1),
        lri::NAMEPLATE_LOCATION => ("Device name", "", 1),
        lri::NAMEPLATE_PKG_REV => ("Firmware version", "", 1),
        lri::NAMEPLATE_MODEL => ("Device model", "", 1),
        lri::NAMEPLATE_MAIN_MODEL => ("Device class", "", 1),
        lri::OPERATION_HEALTH => ("Device status", "", 1),
        lri::OPERATION_GRI_SW_STT => ("Grid relay status", "", 1),
        _ => ("Register", "", 1),
    };
    let value = match (record.len(), (code >> 24) as u8) {
        (16, _) => {
            let raw = get_longlong(record, 8);
            (raw != NAN_S64 && raw as u64 != NAN_U64).then(|| raw.to_string())
        }
        (_, _) if code_lri == lri::NAMEPLATE_PKG_REV => {
            Some(InverterData::version_to_string(get_ulong(record, 24)))
        }
        (_, DT_STRING) => string_value(record).filter(|text| !text.is_empty()),
        (_, DT_STATUS) => attribute(record).map(|tag| {
            let label = crate::smadata2::tags::desc_or(tag, "");
            if label.is_empty() {
                tag.to_string()
            } else {
                format!("{label} ({tag})")
            }
        }),
        _ => {
            let raw = get_long(record, 16);
            (raw != NAN_S32 && raw as u32 != NAN_U32).then(|| {
                if scale == 1 {
                    raw.to_string()
                } else {
                    (f64::from(raw) / f64::from(scale)).to_string()
                }
            })
        }
    }?;
    let channel = if channel == 0 {
        String::new()
    } else {
        format!(" / {channel}")
    };
    let unit = if unit.is_empty() {
        String::new()
    } else {
        format!(" {unit}")
    };
    Some(format!(
        "{label} (0x{code_lri:08X}{channel}) = {value}{unit}"
    ))
}

fn decode_record(rec: &[u8], recordsize: usize, inv: &mut InverterData) {
    let code = get_ulong(rec, 0);
    let lri_code = code & 0x00FF_FF00;
    let cls = (code & 0xFF) as u8;
    let data_type = (code >> 24) as u8;
    let datetime = get_ulong(rec, 4) as i64;

    // "We can't rely on dataType because it can be both 0x00 or 0x40 for
    // DWORDs" — pick 64 vs 32 bit by record size like SBFspot does.
    let v64 = if recordsize == 16 { value64(rec) } else { 0 };
    let v32 = if recordsize != 16 && data_type != DT_STRING && data_type != DT_STATUS {
        value32(rec)
    } else {
        0
    };

    // Retain presence separately from the legacy zero-filled snapshot.
    let numeric32 = recordsize != 16 && data_type != DT_STRING && data_type != DT_STATUS;
    if numeric32 {
        let raw = get_long(rec, 16);
        if raw != NAN_S32 && raw as u32 != NAN_U32 {
            let spot = &mut inv.live_spot;
            spot.received |= match lri_code {
                lri::GRID_MS_TOT_W => {
                    spot.total_ac_w = Some(raw);
                    true
                }
                lri::GRID_MS_WPHS_A => {
                    spot.phase_ac_w[0] = Some(raw);
                    true
                }
                lri::GRID_MS_WPHS_B => {
                    spot.phase_ac_w[1] = Some(raw);
                    true
                }
                lri::GRID_MS_WPHS_C => {
                    spot.phase_ac_w[2] = Some(raw);
                    true
                }
                lri::DC_MS_WATT if cls != 0 => {
                    spot.tracker_w.insert(cls, raw);
                    true
                }
                lri::DC_MS_VOL
                | lri::DC_MS_AMP
                | lri::GRID_MS_HZ
                | lri::GRID_MS_PH_VPHS_A
                | lri::GRID_MS_PH_VPHS_B
                | lri::GRID_MS_PH_VPHS_C
                | lri::COOLSYS_TMP_NOM
                | lri::BAT_CHA_STT
                | lri::METERING_GRID_MS_TOT_W_OUT
                | lri::METERING_GRID_MS_TOT_W_IN => true,
                _ => false,
            };
        }
    } else if recordsize == 16
        && matches!(lri_code, lri::METERING_TOT_WH_OUT | lri::METERING_DY_WH_OUT)
    {
        let raw = get_longlong(rec, 8);
        inv.live_spot.received |= raw != NAN_S64 && raw as u64 != NAN_U64;
    }

    match lri_code {
        lri::GRID_MS_TOT_W => {
            inv.total_pac = v32;
            inv.sleep_time = datetime; // record time = switch-off time
        }
        lri::GRID_MS_WPHS_A => inv.pac1 = v32,
        lri::GRID_MS_WPHS_B => inv.pac2 = v32,
        lri::GRID_MS_WPHS_C => inv.pac3 = v32,
        lri::GRID_MS_PH_VPHS_A => inv.uac1 = v32,
        lri::GRID_MS_PH_VPHS_B => inv.uac2 = v32,
        lri::GRID_MS_PH_VPHS_C => inv.uac3 = v32,
        lri::GRID_MS_APHS_A_1 | lri::GRID_MS_APHS_A => inv.iac1 = v32,
        lri::GRID_MS_APHS_B_1 | lri::GRID_MS_APHS_B => inv.iac2 = v32,
        lri::GRID_MS_APHS_C_1 | lri::GRID_MS_APHS_C => inv.iac3 = v32,
        lri::GRID_MS_HZ => inv.grid_freq = v32,
        lri::DC_MS_WATT => {
            if cls != 0 {
                inv.mpp.entry(cls).or_default().pdc = v32;
                inv.cal_pdc_tot += v32;
            }
        }
        lri::DC_MS_VOL if cls != 0 => inv.mpp.entry(cls).or_default().udc = v32,
        lri::DC_MS_AMP if cls != 0 => inv.mpp.entry(cls).or_default().idc = v32,
        lri::METERING_TOT_WH_OUT => {
            inv.e_total = v64;
            inv.inverter_datetime = datetime;
        }
        lri::METERING_DY_WH_OUT => {
            inv.e_today = v64;
            inv.inverter_datetime = datetime;
        }
        lri::METERING_TOT_OP_TMS => inv.operation_time = v64,
        lri::METERING_TOT_FEED_TMS => inv.feed_in_time = v64,
        lri::NAMEPLATE_LOCATION => {
            if let Some(device_name) = string_value(rec) {
                inv.device_name = device_name;
            }
            inv.wakeup_time = datetime; // record time = switch-on time
        }
        lri::NAMEPLATE_PKG_REV => {
            if rec.len() >= 28 {
                inv.sw_version = InverterData::version_to_string(get_ulong(rec, 24));
            }
        }
        lri::NAMEPLATE_MODEL => {
            inv.device_type = match attribute(rec) {
                Some(tag) => crate::smadata2::tags::desc_or(tag, "UNKNOWN TYPE").to_string(),
                None => "UNKNOWN TYPE".to_string(),
            };
        }
        lri::NAMEPLATE_MAIN_MODEL => {
            let class = attribute(rec).unwrap_or(8000);
            inv.dev_class = class;
            inv.device_class = crate::smadata2::tags::device_class_name(class).to_string();
        }
        lri::OPERATION_HEALTH => inv.device_status = attribute(rec).unwrap_or(0),
        lri::OPERATION_GRI_SW_STT => inv.grid_relay_status = attribute(rec).unwrap_or(0),
        lri::BAT_CHA_STT => inv.bat_cha_stt = v32 as u32,
        lri::BAT_DIAG_CAPAC_THRP_CNT => inv.bat_diag_capac_thrp_cnt = v32 as u32,
        lri::BAT_DIAG_TOT_AH_IN => inv.bat_diag_tot_ah_in = v32 as u32,
        lri::BAT_DIAG_TOT_AH_OUT => inv.bat_diag_tot_ah_out = v32 as u32,
        lri::BAT_TMP_VAL => inv.bat_tmp_val = v32 as u32,
        lri::BAT_VOL => inv.bat_vol = v32 as u32,
        lri::BAT_AMP => inv.bat_amp = v32,
        lri::COOLSYS_TMP_NOM => inv.temperature = value32(rec),
        lri::METERING_GRID_MS_TOT_W_OUT => inv.metering_grid_ms_tot_w_out = v32,
        lri::METERING_GRID_MS_TOT_W_IN => inv.metering_grid_ms_tot_w_in = v32,
        lri::METERING_CSMP_TOT_WH_IN => {
            inv.csmp_tot_wh_in = v64;
            inv.has_consumption = true;
        }
        lri::METERING_CSMP_TOT_W_IN => {
            inv.csmp_tot_w_in = v32;
            inv.has_consumption = true;
        }
        other => {
            trace!(lri = format!("{other:#010X}"), "ignored record");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_readings_scale_units_and_preserve_zero() {
        let mut record = [0_u8; 28];
        record[..4].copy_from_slice(&(lri::DC_MS_VOL | 2).to_le_bytes());
        record[16..20].copy_from_slice(&23_012i32.to_le_bytes());
        assert_eq!(
            format_reading(&record).as_deref(),
            Some("DC voltage (0x00451F00 / 2) = 230.12 V"),
        );
        record[16..20].copy_from_slice(&0i32.to_le_bytes());
        assert!(format_reading(&record).unwrap().ends_with("= 0 V"));
        record[16..20].copy_from_slice(&NAN_S32.to_le_bytes());
        assert!(format_reading(&record).is_none());
    }

    #[test]
    fn live_power_distinguishes_sma_sentinel_from_zero() {
        let mut inverter = InverterData::new(String::new());
        let mut dc = [0_u8; 28];
        dc[..4].copy_from_slice(&(lri::DC_MS_WATT | 1).to_le_bytes());
        dc[16..20].copy_from_slice(&NAN_S32.to_le_bytes());
        decode_record(&dc, dc.len(), &mut inverter);
        assert!(inverter.live_spot.tracker_w.is_empty());
        assert!(!inverter.live_spot.received);
        assert_eq!(inverter.mpp[&1].pdc, 0);

        dc[16..20].copy_from_slice(&0_i32.to_le_bytes());
        decode_record(&dc, dc.len(), &mut inverter);
        assert_eq!(inverter.live_spot.tracker_w.get(&1), Some(&0));
        assert!(inverter.live_spot.received);
        inverter.reset_spot();
        assert!(inverter.live_spot.tracker_w.is_empty());
    }
}

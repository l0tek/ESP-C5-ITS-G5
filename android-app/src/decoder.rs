use crate::model::{Observation, PacketDetail, SignalLamp};
use c_its_parser::{Headers, ItsMessage, de};

/// Strip only validated, unfragmented 802.11 data + LLC/SNAP headers.
pub fn geonetworking_payload(frame: &[u8]) -> Result<&[u8], String> {
    if !(32..=crate::stream::MAX_FRAME).contains(&frame.len()) {
        return Err("Frame zu kurz/lang".into());
    }
    let fc = u16::from_le_bytes([frame[0], frame[1]]);
    let subtype = (fc >> 4) & 15;
    if fc & 15 != 8 || ![0, 8].contains(&subtype) {
        return Err("Kein unterstützter Datenframe".into());
    }
    if fc & 0x4300 != 0 || fc & 0x0400 != 0 || frame[22] & 15 != 0 {
        return Err("DS-, verschlüsselte oder fragmentierte Frames nicht unterstützt".into());
    }
    let header_len = 24
        + if subtype == 8 { 2 } else { 0 }
        + if subtype == 8 && fc & 0x8000 != 0 {
            4
        } else {
            0
        };
    if subtype == 8 && frame[24] & 0x80 != 0 {
        return Err("A-MSDU nicht unterstützt".into());
    }
    let llc = frame
        .get(header_len..header_len + 8)
        .ok_or("LLC-Header fehlt")?;
    if llc != [0xaa, 0xaa, 3, 0, 0, 0, 0x89, 0x47] {
        return Err("Kein GeoNetworking-LLC/SNAP".into());
    }
    let payload = &frame[header_len + 8..];
    if payload.len() < 12 {
        return Err("GeoNetworking-Header abgeschnitten".into());
    }
    Ok(payload)
}

pub fn decode_frame(frame: &[u8], received_ms: u64) -> Result<Observation, String> {
    let payload = geonetworking_payload(frame)?;
    // The upstream GN parser has unchecked slices for some malformed secured packets.
    // Isolate these failures at the untrusted radio-data boundary.
    std::panic::catch_unwind(|| {
        let message = de::decode(payload, Headers::GnBtp)?;
        observation(message, received_ms)
    })
    .map_err(|_| "Parser hat beschädigtes Paket verworfen".to_string())?
}

fn coordinates(lat: i32, lon: i32) -> Result<(f64, f64), String> {
    if !(-900_000_000..=900_000_000).contains(&lat)
        || !(-1_800_000_000..=1_800_000_000).contains(&lon)
    {
        return Err("Position nicht verfügbar oder außerhalb WGS84".into());
    }
    Ok((f64::from(lat) / 10_000_000., f64::from(lon) / 10_000_000.))
}

fn infrastructure(
    geonetworking: Option<c_its_parser::gn::Packet<'_>>,
    station_id: u32,
    kind: &str,
    received_ms: u64,
) -> Result<Observation, String> {
    let position = geonetworking
        .and_then(|packet| packet.source_position_vector())
        .ok_or("GeoNetworking-Quellposition fehlt")?;
    let (latitude, longitude) = coordinates(position.latitude, position.longitude)?;
    Ok(Observation {
        details: Vec::new(),
        signal_lamps: Vec::new(),
        key: format!("{}:{station_id}", kind.to_ascii_lowercase()),
        station_id,
        kind: kind.into(),
        latitude,
        longitude,
        speed_kmh: None,
        heading: None,
        station_type: 0,
        terminated: false,
        received_ms,
    })
}

use c_its_parser::standards::dsrc_2_2_1::etsi_its_dsrc::{MovementPhaseState, VehicleID};

fn phase_color(state: MovementPhaseState) -> &'static str {
    match state {
        MovementPhaseState::stop_Then_Proceed | MovementPhaseState::stop_And_Remain => "red",
        MovementPhaseState::pre_Movement => "red-yellow",
        MovementPhaseState::permissive_Movement_Allowed
        | MovementPhaseState::protected_Movement_Allowed => "green",
        MovementPhaseState::permissive_clearance
        | MovementPhaseState::protected_clearance
        | MovementPhaseState::caution_Conflicting_Traffic => "yellow",
        MovementPhaseState::dark => "dark",
        MovementPhaseState::unavailable => "unknown",
    }
}

fn observation(message: ItsMessage<'_>, received_ms: u64) -> Result<Observation, String> {
    use c_its_parser::standards::cam_1_4_1::cam_pdu_descriptions::HighFrequencyContainer;
    let mut out = Observation {
        details: Vec::new(),
        signal_lamps: Vec::new(),
        key: String::new(),
        station_id: 0,
        kind: String::new(),
        latitude: 0.,
        longitude: 0.,
        speed_kmh: None,
        heading: None,
        station_type: 0,
        terminated: false,
        received_ms,
    };
    match message {
        ItsMessage::Cam { etsi, .. } => {
            out.station_id = etsi.header.station_id.0;
            out.key = format!("cam:{}", out.station_id);
            out.kind = "CAM".into();
            let params = &etsi.cam.cam_parameters;
            out.station_type = params.basic_container.station_type.0;
            detail(
                &mut out,
                "Stationstyp",
                station_type(params.basic_container.station_type.0),
            );
            let altitude = params
                .basic_container
                .reference_position
                .altitude
                .altitude_value
                .0;
            if altitude != 800001 {
                detail(
                    &mut out,
                    "Höhe",
                    format!("{:.2} m", f64::from(altitude) / 100.),
                );
            }
            detail(
                &mut out,
                "Positionsgenauigkeit",
                format!(
                    "{:?}",
                    params
                        .basic_container
                        .reference_position
                        .position_confidence_ellipse
                ),
            );
            detail(
                &mut out,
                "Erzeugungszeit (ms modulo 65536)",
                etsi.cam.generation_delta_time.0,
            );
            if let Some(low) = &params.low_frequency_container {
                detail(
                    &mut out,
                    "Fahrzeugrolle, Beleuchtung und Historie",
                    format!("{low:?}"),
                );
            }
            if let Some(special) = &params.special_vehicle_container {
                detail(&mut out, "Sonderfahrzeug", format!("{special:?}"));
            }
            let pos = &params.basic_container.reference_position;
            (out.latitude, out.longitude) = coordinates(pos.latitude.0, pos.longitude.0)?;
            if let HighFrequencyContainer::basicVehicleContainerHighFrequency(hf) =
                &params.high_frequency_container
            {
                detail(
                    &mut out,
                    "Fahrtrichtung",
                    match hf.drive_direction {
                        c_its_parser::standards::cdd_1_3_1_1::its_container::DriveDirection::forward => "Vorwärts",
                        c_its_parser::standards::cdd_1_3_1_1::its_container::DriveDirection::backward => "Rückwärts",
                        _ => "Nicht verfügbar",
                    },
                );
                if hf.vehicle_length.vehicle_length_value.0 < 1023 {
                    detail(
                        &mut out,
                        "Fahrzeuglänge",
                        format!(
                            "{:.1} m",
                            f64::from(hf.vehicle_length.vehicle_length_value.0) / 10.
                        ),
                    );
                }
                if hf.vehicle_width.0 < 62 {
                    detail(
                        &mut out,
                        "Fahrzeugbreite",
                        format!("{:.1} m", f64::from(hf.vehicle_width.0) / 10.),
                    );
                }
                if hf
                    .longitudinal_acceleration
                    .longitudinal_acceleration_value
                    .0
                    != 161
                {
                    detail(
                        &mut out,
                        "Längsbeschleunigung",
                        format!(
                            "{:.1} m/s²",
                            f64::from(
                                hf.longitudinal_acceleration
                                    .longitudinal_acceleration_value
                                    .0
                            ) / 10.
                        ),
                    );
                }
                if let Some(lane) = &hf.lane_position {
                    detail(&mut out, "Fahrspur (ETSI)", lane.0);
                }
                if let Some(angle) = &hf.steering_wheel_angle {
                    detail(
                        &mut out,
                        "Lenkwinkel / Genauigkeit (ETSI)",
                        format!("{angle:?}"),
                    );
                }
                detail(
                    &mut out,
                    "Gierrate / Genauigkeit (ETSI)",
                    format!("{:?}", hf.yaw_rate),
                );
                detail(
                    &mut out,
                    "Krümmung / Genauigkeit (ETSI)",
                    format!("{:?}", hf.curvature),
                );
                if hf.speed.speed_value.0 < 16383 {
                    out.speed_kmh = Some(f64::from(hf.speed.speed_value.0) * 0.036);
                }
                if hf.heading.heading_value.0 <= 3600 {
                    out.heading = Some(f64::from(hf.heading.heading_value.0) / 10.);
                }
            }
        }
        ItsMessage::DenmV1 { etsi, .. } => {
            let m = &etsi.denm.management;
            out.station_id = m.action_id.originating_station_id.0;
            out.key = format!("denm:{}:{}", out.station_id, m.action_id.sequence_number.0);
            out.kind = "DENM".into();
            out.station_type = m.station_type.0;
            detail(&mut out, "Ereignisnummer", m.action_id.sequence_number.0);
            detail(
                &mut out,
                "Erkennungszeit (ms seit 01.01.2004 UTC)",
                m.detection_time.0,
            );
            detail(
                &mut out,
                "Referenzzeit (ms seit 01.01.2004 UTC)",
                m.reference_time.0,
            );
            detail(
                &mut out,
                "Gültigkeitsdauer",
                format!("{} s", m.validity_duration.0),
            );
            if let Some(situation) = &etsi.denm.situation {
                detail(
                    &mut out,
                    "Ereignisursache / Untertyp (ETSI)",
                    format!("{:?}", situation.event_type),
                );
                detail(
                    &mut out,
                    "Informationsqualität",
                    situation.information_quality.0,
                );
            }
            out.terminated = m.termination.is_some();
            if !out.terminated {
                (out.latitude, out.longitude) =
                    coordinates(m.event_position.latitude.0, m.event_position.longitude.0)?;
            }
        }
        ItsMessage::DenmV2 { etsi, .. } => {
            let m = &etsi.denm.management;
            out.station_id = m.action_id.originating_station_id.0;
            out.key = format!("denm:{}:{}", out.station_id, m.action_id.sequence_number.0);
            out.kind = "DENM".into();
            out.station_type = m.station_type.0;
            detail(&mut out, "Ereignisnummer", m.action_id.sequence_number.0);
            detail(
                &mut out,
                "Erkennungszeit (ms seit 01.01.2004 UTC)",
                m.detection_time.0,
            );
            detail(
                &mut out,
                "Referenzzeit (ms seit 01.01.2004 UTC)",
                m.reference_time.0,
            );
            detail(
                &mut out,
                "Gültigkeitsdauer",
                format!("{} s", m.validity_duration.0),
            );
            if let Some(situation) = &etsi.denm.situation {
                detail(
                    &mut out,
                    "Ereignisursache / Untertyp (ETSI)",
                    format!("{:?}", situation.event_type),
                );
                detail(
                    &mut out,
                    "Informationsqualität",
                    situation.information_quality.0,
                );
            }
            out.terminated = m.termination.is_some();
            if !out.terminated {
                (out.latitude, out.longitude) =
                    coordinates(m.event_position.latitude.0, m.event_position.longitude.0)?;
            }
        }
        ItsMessage::Spatem {
            geonetworking,
            etsi,
            ..
        } => {
            let mut out = infrastructure(
                geonetworking,
                etsi.header.station_id.0,
                "SPATEM",
                received_ms,
            )?;
            for intersection in &etsi.spat.intersections.0 {
                let id = intersection_id(&intersection.id);
                detail(&mut out, "Kreuzung", &id);
                for state in &intersection.states.0 {
                    if let Some(current) = state.state_time_speed.0.first() {
                        out.signal_lamps.push(SignalLamp {
                            group: state.signal_group.0,
                            color: phase_color(current.event_state).into(),
                        });
                    }
                    for event in &state.state_time_speed.0 {
                        detail(
                            &mut out,
                            &format!("Kreuzung {id} · Signalgruppe {}", state.signal_group.0),
                            phase_name(&format!("{:?}", event.event_state)),
                        );
                        if let Some(timing) = &event.timing {
                            detail(
                                &mut out,
                                "Schaltzeitmarken (0,1 s seit Stundenbeginn; 36000/36001 Sonderwerte)",
                                format!(
                                    "frühestens {}; spätestens {}; wahrscheinlich {}",
                                    timing.min_end_time.0,
                                    timing
                                        .max_end_time
                                        .as_ref()
                                        .map(|t| t.0.to_string())
                                        .unwrap_or_else(|| "–".into()),
                                    timing
                                        .likely_time
                                        .as_ref()
                                        .map(|t| t.0.to_string())
                                        .unwrap_or_else(|| "–".into())
                                ),
                            );
                        }
                    }
                }
            }
            return Ok(out);
        }
        ItsMessage::Mapem {
            geonetworking,
            etsi,
            ..
        } => {
            let mut out = infrastructure(
                geonetworking,
                etsi.header.station_id.0,
                "MAPEM",
                received_ms,
            )?;
            detail(&mut out, "Kartenrevision", etsi.map.msg_issue_revision.0);
            if let Some(intersections) = &etsi.map.intersections {
                for intersection in &intersections.0 {
                    let id = intersection_id(&intersection.id);
                    detail(&mut out, "Kreuzung", &id);
                    for lane in &intersection.lane_set.0 {
                        detail(
                            &mut out,
                            &format!("Kreuzung {id} · Spur {}", lane.lane_id.0),
                            format!(
                                "Zufahrt {:?}; Ausfahrt {:?}",
                                lane.ingress_approach, lane.egress_approach
                            ),
                        );
                        if let Some(connections) = &lane.connects_to {
                            for connection in &connections.0 {
                                detail(
                                    &mut out,
                                    "Fahrbeziehung",
                                    format!(
                                        "Spur {} → Spur {}; Signalgruppe {}",
                                        lane.lane_id.0,
                                        connection.connecting_lane.lane.0,
                                        connection
                                            .signal_group
                                            .as_ref()
                                            .map(|g| g.0.to_string())
                                            .unwrap_or_else(|| "–".into())
                                    ),
                                );
                            }
                        }
                    }
                }
            }
            return Ok(out);
        }
        ItsMessage::Srem {
            geonetworking,
            etsi,
            ..
        } => {
            let mut out =
                infrastructure(geonetworking, etsi.header.station_id.0, "SREM", received_ms)?;
            let requester = match &etsi.srm.requestor.id {
                VehicleID::stationID(id) => format!("ITS-Station {}", id.0),
                VehicleID::entityID(id) => format!("temporäre ID {:02X?}", id.0.as_ref()),
            };
            detail(&mut out, "Absender", requester);
            if let Some(requests) = &etsi.srm.requests {
                for package in &requests.0 {
                    let request = &package.request;
                    detail(&mut out, "Kreuzung", intersection_id(&request.id));
                    detail(&mut out, "Anfrage-ID", request.request_id.0);
                    detail(
                        &mut out,
                        "Prioritätsanfrage",
                        format!("{:?}", request.request_type),
                    );
                    detail(&mut out, "Zufahrt", format!("{:?}", request.in_bound_lane));
                    if let Some(lane) = &request.out_bound_lane {
                        detail(&mut out, "Ausfahrt", format!("{lane:?}"));
                    }
                    if let Some(minute) = &package.minute {
                        detail(&mut out, "Ankunft (Minute des Jahres)", minute.0);
                    }
                    if let Some(second) = &package.second {
                        detail(&mut out, "Ankunft (ms in Minute)", second.0);
                    }
                    if let Some(duration) = &package.duration {
                        detail(&mut out, "Angefragte Dauer (ms)", duration.0);
                    }
                }
            }
            return Ok(out);
        }
    }
    Ok(out)
}

fn detail(out: &mut Observation, label: &str, value: impl std::fmt::Display) {
    // Bound the data passed to the WebView even for large optional containers.
    if out.details.len() < 128 {
        out.details.push(PacketDetail {
            label: label.into(),
            value: {
                let text = value.to_string();
                let mut bounded: String = text.chars().take(2048).collect();
                if text.chars().count() > 2048 {
                    bounded.push_str(" … (gekürzt)");
                }
                bounded
            },
        });
    }
}

fn intersection_id(
    id: &c_its_parser::standards::dsrc_2_2_1::etsi_its_dsrc::IntersectionReferenceID,
) -> String {
    format!(
        "{} / {}",
        id.region
            .as_ref()
            .map(|r| r.0.to_string())
            .unwrap_or_else(|| "Region nicht angegeben".into()),
        id.id.0
    )
}

fn phase_name(state: &str) -> String {
    match state {
        "unavailable" => "Nicht verfügbar",
        "dark" => "Dunkel / ausgeschaltet",
        "stop_Then_Proceed" => "Halt, danach Weiterfahrt erlaubt",
        "stop_And_Remain" => "Halt / Rot",
        "pre_Movement" => "Vorbereitungsphase",
        "permissive_Movement_Allowed" => "Freigabe mit Wartepflicht",
        "protected_Movement_Allowed" => "Geschützte Freigabe / Grün",
        "permissive_clearance" => "Räumphase mit Wartepflicht",
        "protected_clearance" => "Geschützte Räumphase / Gelb",
        "caution_Conflicting_Traffic" => "Vorsicht, kreuzender Verkehr",
        _ => state,
    }
    .into()
}

fn station_type(value: u8) -> String {
    let name = match value {
        0 => "Unbekannt",
        1 => "Fußgänger",
        2 => "Radfahrer",
        3 => "Moped",
        4 => "Motorrad",
        5 => "Pkw",
        6 => "Bus",
        7 => "Leichter Lkw",
        8 => "Schwerer Lkw",
        9 => "Anhänger",
        10 => "Sonderfahrzeug",
        11 => "Straßenbahn",
        15 => "Straßeninfrastruktur",
        _ => "Weiterer Typ",
    };
    format!("{name} ({value})")
}

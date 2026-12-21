use super::*;
use ppl_engine::{Cancellation, Operation, Status, firmware_options::Options, source::Source};
use serde_json::json;

/// One-shot adapter: never pretends separate helper invocations share state.
/// Stateful HLE scenarios require a future structured live-session adapter.
pub fn run_firmware(s: &LoadedScenario, options: &Options, cancel: &Cancellation) -> BackendRun {
    if s.scenario.initial.seed != 0 {
        return BackendRun::unsupported(
            BackendId::FirmwareHle,
            s,
            "Firmware RNG seeding has no verified PPL mapping; nondefault initial.seed cannot be established",
        );
    }
    if s.scenario.schema_version == 2
        || s.scenario
            .steps
            .iter()
            .filter(|x| matches!(x, Step::Run { .. }))
            .count()
            > 1
        || s.scenario.initial.setup_entry.is_some()
        || s.scenario.steps.iter().any(|x| {
            matches!(
                x,
                Step::PowerOff { .. }
                    | Step::Restart { .. }
                    | Step::Key { .. }
                    | Step::Touch { .. }
            )
        })
    {
        return run_live(s, options, cancel);
    }
    if let Err(reason) = s.verify_identity() {
        let mut result = BackendRun::new(BackendId::FirmwareHle, s);
        result.status = RunStatus::InfrastructureError;
        result.reason = Some(reason);
        return result;
    }
    let runs = s
        .scenario
        .steps
        .iter()
        .filter(|x| matches!(x, Step::Run { .. }))
        .count();
    if runs > 1
        || s.scenario.initial.setup_entry.is_some()
        || !s.scenario.initial.settings.is_empty()
        || s.scenario.steps.iter().any(|x| {
            matches!(
                x,
                Step::Observe { .. }
                    | Step::Key { .. }
                    | Step::Touch { .. }
                    | Step::PowerOff { .. }
                    | Step::Restart { .. }
            )
        })
    {
        return BackendRun::unsupported(
            BackendId::FirmwareHle,
            s,
            "One-shot firmware adapter cannot establish retained state, initial settings/setup, variable probes, physical input or power cycles; use live-session tests until a structured session adapter is available",
        );
    }
    if s.scenario
        .constraints
        .get(&BackendId::FirmwareHle)
        .is_some_and(|c| c.firmware_build.is_some())
    {
        return BackendRun::unsupported(
            BackendId::FirmwareHle,
            s,
            "Firmware Report identifies the ELF hash but not a verified build number; build constraint cannot be established",
        );
    }
    let actual_hash = options
        .firmware
        .as_ref()
        .and_then(|p| std::fs::read(p).ok())
        .map(|b| crate::sha256_hex(&b));
    if let Some(required) = s
        .scenario
        .constraints
        .get(&BackendId::FirmwareHle)
        .and_then(|c| c.firmware_sha256.as_ref())
    {
        if actual_hash.as_ref() != Some(required) {
            return BackendRun::unsupported(
                BackendId::FirmwareHle,
                s,
                "configured firmware does not match the fixture's required SHA-256",
            );
        }
    }
    let mut report = BackendRun::new(BackendId::FirmwareHle, s);
    report.provenance.firmware_sha256 = actual_hash;
    let mut last_image = None;
    let temporary = match tempfile::tempdir() {
        Ok(t) => t,
        Err(e) => return BackendRun::unavailable(BackendId::FirmwareHle, s, e.to_string()),
    };
    for step in &s.scenario.steps {
        let data = match step {
            Step::Check { .. } | Step::Run { .. } => {
                let mut opts = options.clone();
                let op = if let Step::Run { entry, args, .. } = step {
                    opts.entry = Some(entry.clone());
                    opts.args = serde_json::to_string(args).unwrap();
                    opts.screenshot = Some(temporary.path().join("screen.png"));
                    Operation::Run
                } else {
                    Operation::Check
                };
                let source = match Source::text(&s.source, &s.scenario.id) {
                    Ok(x) => x,
                    Err(e) => {
                        report.status = RunStatus::InfrastructureError;
                        report.reason = Some(e);
                        return report;
                    }
                };
                let raw = ppl_engine::firmware::execute(source, op, &opts, cancel);
                if let Some(hash) = raw.backend["report"]["firmware_sha256"].as_str() {
                    report.provenance.firmware_sha256 = Some(hash.to_owned());
                }
                if let Some(path) = &opts.screenshot {
                    last_image = std::fs::read(path)
                        .ok()
                        .and_then(|bytes| ppl_graphics::Grob::read_png(&bytes).ok())
                        .map(|g| Image::from(&g));
                }
                let status = match raw.status {
                    Status::Success => "success",
                    Status::InvalidSource => "compile_error",
                    Status::RuntimeError => "runtime_error",
                    Status::Unsupported => "unsupported",
                    Status::TimedOut => "timed_out",
                    Status::Cancelled => "cancelled",
                    Status::InvalidArguments => "invalid_arguments",
                    Status::Indeterminate => "unobserved",
                    _ => {
                        report.status = RunStatus::InfrastructureError;
                        "infrastructure_error"
                    }
                };
                let mut data = json!({"status":status});
                if op == Operation::Run {
                    data["return_value"] = raw.return_value.clone().unwrap_or_default();
                    data["output"] = json!(
                        raw.output
                            .iter()
                            .filter(|o| o.kind == "print")
                            .filter_map(|o| o.text.clone())
                            .collect::<Vec<_>>()
                    );
                    if raw.status == Status::Success && raw.return_value.is_none() {
                        data["status"] = json!("unobserved");
                        data["reason"] = json!(
                            "firmware result was not decoded; inspect retained raw representation"
                        );
                    }
                    if let Some(e) = &raw.error {
                        data["error"] = json!({"kind":format!("{:?}",e.kind),"message":e.message,"line":raw.runtime_errors.first().and_then(|e|e.line),"column":raw.runtime_errors.first().and_then(|e|e.column)});
                    }
                } else {
                    data["diagnostics"]=json!(raw.diagnostics.iter().map(|d|json!({"severity":d.severity,"code":d.code,"message":d.message,"line":d.line,"column":d.column})).collect::<Vec<_>>());
                }
                report.raw_reports.push(serde_json::to_value(raw).unwrap());
                data
            }
            Step::Capture { .. } => match &last_image {
                Some(i) => json!({"status":"success","image":i}),
                None => {
                    json!({"status":"unobserved","reason":"no decoded screenshot from preceding Run"})
                }
            },
            _ => unreachable!("preflight capability check"),
        };
        report.observations.push(Observation {
            step: step.id().into(),
            data,
        });
    }
    report
}

/// Preserve forensics before the scenario's disposable profile is removed.
/// Debug data never participates in semantic comparisons.
fn execution_evidence(
    profile: &std::path::Path,
    request: u64,
    o: &ppl_engine::session::ExecutionObservation,
) -> serde_json::Value {
    let mut raw = serde_json::to_value(o).unwrap();
    let hash = o.runtime["invocations"][0]["source_sha256"]
        .as_str()
        .unwrap_or("");
    raw["debug_capture"] = match job_debug(profile, request, hash) {
        Ok(debug) => {
            json!({"status":"captured","request":request,"source_sha256":hash,"data":debug})
        }
        Err(reason) => json!({"status":"unavailable","request":request,"reason":reason}),
    };
    raw
}
fn job_debug(
    profile: &std::path::Path,
    request: u64,
    source_hash: &str,
) -> Result<serde_json::Value, String> {
    use std::io::Read;
    const LIMIT: u64 = 4 * 1024 * 1024;
    let parent = profile.join("ide-reports");
    let metadata = std::fs::symlink_metadata(&parent).map_err(|e| e.to_string())?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("Invalid job-report directory".into());
    }
    let path = parent.join(format!("request-{request}.json"));
    let metadata = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() > LIMIT {
        return Err("Job report must be a bounded regular file".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > LIMIT {
        return Err("Job report grew beyond its bound".into());
    }
    let report: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if report["request"] != request
        || source_hash.is_empty()
        || report["source_sha256"] != source_hash
    {
        return Err("Job diagnostics request/source identity differs".into());
    }
    let debug = report.get("debug").ok_or("Job has no debug bundle")?;
    if !debug.is_object() || debug["schema_version"] != 1 || !debug["threads"].is_array() {
        return Err("Job debug bundle schema is unavailable or invalid".into());
    }
    Ok(debug.clone())
}

fn execution_data(o: &ppl_engine::session::ExecutionObservation) -> serde_json::Value {
    let gaps = o.runtime.get("wire_observation_gaps");
    let semantic_gap = gaps.is_some_and(|value| {
        value.as_array().is_none_or(|items| {
            items.iter().any(|gap| {
                !matches!(
                    gap["scope"].as_str(),
                    Some("raw_value_representations" | "runtime_call_history")
                )
            })
        })
    });
    let status = if semantic_gap {
        "unobserved"
    } else {
        match o.status.as_str() {
            "completed" if o.body_entered && o.completed => {
                if o.return_value.is_some() {
                    "success"
                } else {
                    "unobserved"
                }
            }
            "runtime_error" => "runtime_error",
            "cancelled" => "cancelled",
            "timed_out" => "timed_out",
            "invalid_arguments" => "invalid_arguments",
            _ => "infrastructure_error",
        }
    };
    let mut value = json!({"status":status,"return_value":o.return_value,"output":o.output.iter().filter(|e|e.kind=="print").filter_map(|e|e.text.clone()).collect::<Vec<_>>()});
    if semantic_gap {
        value["observation_gap"] = gaps.cloned().unwrap();
    }
    if let Some(d) = o.diagnostics.iter().find(|d| d.severity == "error") {
        value["error"] =
            json!({"kind":"RuntimeError","message":d.message,"line":d.line,"column":d.column});
    }
    value
}
fn run_live(s: &LoadedScenario, options: &Options, cancel: &Cancellation) -> BackendRun {
    use ppl_engine::{
        live::{LiveSession, copy_profile},
        session::Command,
    };
    use std::{collections::BTreeMap, time::Duration};
    if let Err(reason) = s.verify_identity() {
        let mut r = BackendRun::new(BackendId::FirmwareHle, s);
        r.status = RunStatus::InfrastructureError;
        r.reason = Some(reason);
        return r;
    }
    let mut report = BackendRun::new(BackendId::FirmwareHle, s);
    if s.scenario
        .constraints
        .get(&BackendId::FirmwareHle)
        .is_some_and(|c| c.firmware_build.is_some())
    {
        return BackendRun::unsupported(
            BackendId::FirmwareHle,
            s,
            "Session identifies firmware by ELF hash; build-number constraint unavailable",
        );
    }
    if s.scenario
        .steps
        .iter()
        .any(|x| matches!(x, Step::Observe { .. }))
    {
        return BackendRun::unsupported(
            BackendId::FirmwareHle,
            s,
            "Use authored probe entries for retained variables; raw key/touch delivery is not yet correlated in the differential driver",
        );
    }
    let actual = options
        .firmware
        .as_ref()
        .and_then(|p| std::fs::read(p).ok())
        .map(|b| crate::sha256_hex(&b));
    if s.scenario
        .constraints
        .get(&BackendId::FirmwareHle)
        .and_then(|c| c.firmware_sha256.as_ref())
        .is_some_and(|h| Some(h) != actual.as_ref())
    {
        return BackendRun::unsupported(
            BackendId::FirmwareHle,
            s,
            "Configured ELF differs from required exact firmware SHA",
        );
    }
    report.provenance.firmware_sha256 = actual;
    let temporary = match tempfile::tempdir() {
        Ok(t) => t,
        Err(e) => return BackendRun::unavailable(BackendId::FirmwareHle, s, e.to_string()),
    };
    let profile = temporary.path().join("profile");
    let Some(initial) = &options.init_data else {
        return BackendRun::unavailable(
            BackendId::FirmwareHle,
            s,
            "Stateful scenarios require initialized firmware storage (--firmware-init-data)",
        );
    };
    for drive in ["A", "C"] {
        if let Err(e) = copy_profile(&initial.join(drive), &profile.join(drive)) {
            return BackendRun::unavailable(BackendId::FirmwareHle, s, e);
        }
    }
    let mut live = match LiveSession::spawn(options, &profile, cancel) {
        Ok(l) => Some(l),
        Err(e) => return BackendRun::unavailable(BackendId::FirmwareHle, s, e),
    };
    let mut sources = s.sources.clone();
    if !s.source.is_empty() {
        sources.insert("ZZT_DFDEFAULT".into(), s.source.clone());
    }
    let mut imported = BTreeMap::<String, String>::new();
    let mut active = BTreeMap::<String, (u64, String, String, String)>::new();
    let mut id = 0u64;
    let mut last_image = None;
    let work = (|| -> Result<(), String> {
        if !s.scenario.initial.settings.is_empty() {
            let body = s
                .scenario
                .initial
                .settings
                .iter()
                .map(|(name, value)| format!("{name}:={value};"))
                .collect::<String>();
            let source = format!("EXPORT ZZTDIFSET() BEGIN {body} RETURN 1; END;");
            id += 1;
            let r = live.as_mut().unwrap().request(
                id,
                &Command::StoreProgram {
                    request: id,
                    name: "ZZT_DFSETUP".into(),
                    source: source.clone(),
                    expected_previous_sha256: None,
                },
                options.timeout,
                cancel,
            )?;
            if !r.success {
                return Err(r.message);
            }
            id += 1;
            let r = live.as_mut().unwrap().request(
                id,
                &Command::RunStored {
                    request: id,
                    name: "ZZT_DFSETUP".into(),
                    source_sha256: crate::sha256_hex(source.as_bytes()),
                    entry: "ZZTDIFSET".into(),
                    arguments: String::new(),
                },
                options.timeout,
                cancel,
            )?;
            if !r.success || r.execution.as_ref().is_none_or(|o| o.status != "completed") {
                return Err("Initial firmware settings routine failed".into());
            }
        }
        if let Some(entry) = &s.scenario.initial.setup_entry {
            let source = sources
                .get("ZZT_DFDEFAULT")
                .ok_or("initial setup_entry needs a default program")?
                .clone();
            id += 1;
            let r = live.as_mut().unwrap().request(
                id,
                &Command::StoreProgram {
                    request: id,
                    name: "ZZT_DFDEFAULT".into(),
                    source: source.clone(),
                    expected_previous_sha256: None,
                },
                options.timeout,
                cancel,
            )?;
            if !r.success {
                return Err(r.message);
            }
            imported.insert("ZZT_DFDEFAULT".into(), crate::sha256_hex(source.as_bytes()));
            id += 1;
            let r = live.as_mut().unwrap().request(
                id,
                &Command::RunStored {
                    request: id,
                    name: "ZZT_DFDEFAULT".into(),
                    source_sha256: imported["ZZT_DFDEFAULT"].clone(),
                    entry: entry.clone(),
                    arguments: String::new(),
                },
                options.timeout,
                cancel,
            )?;
            if !r.success {
                return Err(r.message);
            }
        }
        for step in &s.scenario.steps {
            if cancel.cancelled() {
                return Err("Scenario cancelled".into());
            }
            if !active.is_empty()
                && !matches!(
                    step,
                    Step::Await { .. }
                        | Step::Key { .. }
                        | Step::Touch { .. }
                        | Step::Capture { .. }
                )
            {
                return Err(
                    "Await the active invocation before another calculator operation".into(),
                );
            }
            let data=match step{
                Step::Checkpoint{wake,..}=>{
                    id+=1;let result=live.as_mut().ok_or("Calculator process is off; restart before checkpointing")?.checkpoint(id,*wake,Duration::from_secs(60),cancel)?;
                    let data=match &result{
                        ppl_engine::checkpoint::CheckpointResult::Saved{receipt}=>json!({"status":"success","state_kind":receipt.kind,"safe_point":receipt.safe_point,"restores_cpu":receipt.restores_cpu,"restores_framebuffer":receipt.restores_framebuffer}),
                        ppl_engine::checkpoint::CheckpointResult::Deferred{reason}=>json!({"status":"deferred","reason":reason}),
                        ppl_engine::checkpoint::CheckpointResult::Failed{message}=>json!({"status":"checkpoint_error","message":message}),
                    };
                    report.raw_reports.push(json!({"checkpoint_request":id,"result":result}));
                    data
                }
                Step::Start{program,entry,args,..}=>{
                    let hash=imported.get(program).ok_or("Start requires an imported program")?.clone();
                    id+=1;
                    let l=live.as_mut().ok_or("Calculator is off")?;
                    l.send(&Command::RunStored{request:id,name:program.clone(),source_sha256:hash.clone(),entry:entry.clone(),arguments:serde_json::to_string(args).unwrap().trim_start_matches('[').trim_end_matches(']').into()})?;
                    l.await_started(id,&hash,entry,options.compile_timeout,cancel)?;
                    active.insert(step.id().into(),(id,program.clone(),hash,entry.clone()));
                    json!({"status":"success"})
                }
                Step::Await{run,timeout_ms,..}=>{
                    let (request,_,hash,entry)=active.remove(run).ok_or("Await does not reference an active Start")?;
                    let l=live.as_mut().ok_or("Calculator is off")?;
                    let r=l.await_result(request,Duration::from_millis(*timeout_ms),cancel)?;
                    let o=r.execution.ok_or_else(||format!("Await has no runtime evidence: {}",r.message))?;
                    if o.entry!=entry||o.runtime["invocations"][0]["source_sha256"]!=hash{return Err("Await invocation identity mismatch".into());}
                    id+=1;let released=l.request(id,&Command::ReleaseInput{request:id},options.compile_timeout,cancel)?;
                    if !released.success{return Err(released.message);}
                    last_image=o.image.as_ref().map(|i|Image{width:i.width,height:i.height,pixels:i.pixels.clone()});
                    let data=execution_data(&o);report.raw_reports.push(execution_evidence(&profile,request,&o));data
                }
                Step::Key{code,down,..}=>{
                    let run_request=active.values().next().ok_or("Scripted keys require an active Start before Await")?.0;
                    id+=1;let r=live.as_mut().ok_or("Calculator is off")?.request(id,&Command::ScenarioInput{request:id,run_request,input:ppl_engine::session::CalculatorInput::Key{physical:*code as u8,down:*down}},options.timeout,cancel)?;
                    if !r.success{return Err(r.message);}json!({"status":"success","delivery_level":"queued"})
                }
                Step::Touch{status,x,y,..}=>{
                    let run_request=active.values().next().ok_or("Scripted touch requires an active Start before Await")?.0;
                    id+=1;let r=live.as_mut().ok_or("Calculator is off")?.request(id,&Command::ScenarioInput{request:id,run_request,input:ppl_engine::session::CalculatorInput::Touch{status:*status,x:*x,y:*y}},options.timeout,cancel)?;
                    if !r.success{return Err(r.message);}json!({"status":"success","delivery_level":"queued"})
                }
                Step::Import{program,..}|Step::Edit{program,..}=>{
                    let old=imported.get(program).cloned();
                    if matches!(step,Step::Import{..})&&old.is_some(){return Err(format!("{program} already imported"));}
                    if let Step::Edit{source,..}=step {if old.is_none(){return Err("Edit requires an imported program".into());}sources.insert(program.clone(),ppl_engine::source::Source::text(source,program)?.text);}
                    let source=sources.get(program).ok_or("Unknown named program")?.clone();
                    id+=1;let r=live.as_mut().ok_or("Calculator is off; restart first")?.request(id,&Command::StoreProgram{request:id,name:program.clone(),source:source.clone(),expected_previous_sha256:old},options.timeout,cancel)?;
                    if !r.success{return Err(r.message);}
                    let verdict=r.check.ok_or("Named assignment has no exact-source compiler verdict")?;
                    let hash=crate::sha256_hex(source.as_bytes());if !verdict.accepted||verdict.source_sha256!=hash{return Err("Named assignment verdict differs from fixture".into());}
                    imported.insert(program.clone(),hash);json!({"status":"success"})
                }
                Step::Run{entry,args,..}|Step::RunProgram{entry,args,..}=>{
                    let name=if let Step::RunProgram{program,..}=step{program.as_str()}else{"ZZT_DFDEFAULT"};
                    if !imported.contains_key(name){
                        if name!="ZZT_DFDEFAULT"{return Err(format!("{name} must be imported before Run"));}
                        let source=sources.get(name).ok_or("Missing default program")?.clone();
                        id+=1;let r=live.as_mut().ok_or("Calculator is off")?.request(id,&Command::StoreProgram{request:id,name:name.into(),source:source.clone(),expected_previous_sha256:None},options.timeout,cancel)?;
                        if !r.success{return Err(r.message);}imported.insert(name.into(),crate::sha256_hex(source.as_bytes()));
                    }
                    id+=1;let r=live.as_mut().ok_or("Calculator is off")?.request(id,&Command::RunStored{request:id,name:name.into(),source_sha256:imported[name].clone(),entry:entry.clone(),arguments:serde_json::to_string(args).unwrap().trim_start_matches('[').trim_end_matches(']').to_owned()},options.timeout,cancel)?;
                    let o=r.execution.ok_or_else(||format!("No structured execution result: {}",r.message))?;
                    if o.entry!=*entry || o.runtime["invocations"][0]["source_sha256"]!=imported[name]{return Err("Execution source/entry differs from requested program".into());}
                    last_image=o.image.as_ref().map(|i|Image{width:i.width,height:i.height,pixels:i.pixels.clone()});
                    let data=execution_data(&o);report.raw_reports.push(execution_evidence(&profile,id,&o));data
                }
                Step::Probe{program,entry,names,..}=>{
                    let hash=imported.get(program).ok_or("Probe requires an imported program")?.clone();
                    id+=1;let r=live.as_mut().ok_or("Calculator is off")?.request(id,&Command::RunStored{request:id,name:program.clone(),source_sha256:hash.clone(),entry:entry.clone(),arguments:String::new()},options.timeout,cancel)?;
                    let o=r.execution.ok_or_else(||format!("Probe has no structured runtime result: {}",r.message))?;
                    if o.entry!=*entry || o.runtime["invocations"][0]["source_sha256"]!=hash{return Err("Probe source/entry identity differs".into());}
                    let data=if o.status=="completed"&&o.body_entered&&o.completed{super::native::probe_data(o.return_value.as_ref().unwrap_or(&serde_json::Value::Null),names)}else{execution_data(&o)};
                    report.raw_reports.push(execution_evidence(&profile,id,&o));data
                }
                Step::Capture{..}=>last_image.as_ref().map(|i|json!({"status":"success","image":i})).unwrap_or_else(||json!({"status":"unobserved","reason":"no preceding program-output frame"})),
                Step::PowerOff{..}=>{live.as_mut().ok_or("Calculator is already off")?.power_down(Duration::from_secs(60),cancel)?;live.take();json!({"status":"success"})},
                Step::Restart{..}=>{if let Some(l)=live.as_mut(){l.power_down(Duration::from_secs(60),cancel)?;}live.take();live=Some(LiveSession::spawn(options,&profile,cancel)?);json!({"status":"success"})},
                Step::Check{..}=>return Err("Stateful Check requires explicit import verdict; one-shot Check remains available".into()),
                _=>unreachable!("capability preflight"),
            };
            report.observations.push(Observation {
                step: step.id().into(),
                data,
            });
        }
        if !active.is_empty() {
            return Err("Scenario ended with an unawaited invocation".into());
        }
        if let Some(l) = live.as_mut() {
            l.power_down(Duration::from_secs(60), cancel)?;
        }
        Ok(())
    })();
    if let Err(mut reason) = work {
        // A session that failed for another reason than its helper exiting
        // still says what the helper last wrote.
        if let Some(l) = live.as_ref() {
            let stderr = l.helper_stderr();
            let tail: Vec<&str> = stderr.lines().filter(|x| !x.trim().is_empty()).collect();
            let tail = tail[tail.len().saturating_sub(20)..].join("\n");
            if !tail.is_empty() && !reason.contains("last stderr") {
                reason.push_str("; last helper stderr:\n");
                reason.push_str(&tail);
            }
        }
        report.status = RunStatus::InfrastructureError;
        report.reason = Some(reason);
    }
    report
}

#[cfg(test)]
mod forensic_tests {
    use super::*;
    fn projected(scope: &str) -> ppl_engine::session::ExecutionObservation {
        serde_json::from_value(json!({
            "status":"completed", "binding":"stored", "entry":"TEST",
            "body_entered":true, "completed":true,
            "return_value":{"type":"real","value":"42"},
            "return_representation":{"kind":"decoded"}, "output":[],
            "diagnostics":[{"source":"emulator-transport","severity":"warning",
                "code":"firmware_observation_gap", "message":"evidence omitted"}],
            "runtime":{"wire_observation_gaps":[{"scope":scope,"omitted":1}]},
            "image":null
        }))
        .unwrap()
    }
    #[test]
    fn forensic_projection_does_not_invent_a_runtime_error() {
        for scope in ["raw_value_representations", "runtime_call_history"] {
            let data = execution_data(&projected(scope));
            assert_eq!(data["status"], "success");
            assert!(data.get("error").is_none(), "{data}");
        }
    }
    #[test]
    fn omitted_semantic_collections_cannot_become_successful_empty_observations() {
        for scope in [
            "image",
            "complete_output_collection",
            "complete_diagnostic_collection",
            "complete_return_value",
            "future_unknown_scope",
        ] {
            let data = execution_data(&projected(scope));
            assert_eq!(data["status"], "unobserved", "{scope}: {data}");
            assert!(data["observation_gap"].is_array());
        }
    }
    #[test]
    fn a_transport_warning_cannot_hide_the_actual_runtime_error() {
        let mut observation = projected("raw_value_representations");
        observation.status = "runtime_error".into();
        observation.diagnostics.push(
            serde_json::from_value(json!({
                "source":"firmware-runtime", "severity":"error", "message":"actual error", "line":3
            }))
            .unwrap(),
        );
        let data = execution_data(&observation);
        assert_eq!(data["status"], "runtime_error");
        assert_eq!(data["error"]["message"], "actual error");
        assert_eq!(data["error"]["line"], 3);
    }
    #[test]
    fn reports_require_exact_request_and_source_and_survive_profile_removal() {
        let temporary = tempfile::tempdir().unwrap();
        let directory = temporary.path().join("ide-reports");
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("request-7.json");
        let write = |id, hash| {
            std::fs::write(&path,serde_json::to_vec(&json!({"request":id,"source_sha256":hash,"debug":{"schema_version":1,"threads":[{"thread_id":2}],"coherent_machine_snapshot":false}})).unwrap()).unwrap()
        };
        write(7, "source");
        let copied = job_debug(temporary.path(), 7, "source").unwrap();
        write(8, "source");
        assert!(job_debug(temporary.path(), 7, "source").is_err());
        write(7, "changed");
        assert!(job_debug(temporary.path(), 7, "source").is_err());
        temporary.close().unwrap();
        assert_eq!(copied["threads"][0]["thread_id"], 2);
    }
    #[test]
    fn null_debug_data_cannot_claim_a_captured_bundle() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("ide-reports")).unwrap();
        std::fs::write(
            directory.path().join("ide-reports/request-1.json"),
            br#"{"request":1,"source_sha256":"source","debug":null}"#,
        )
        .unwrap();
        assert!(
            job_debug(directory.path(), 1, "source")
                .unwrap_err()
                .contains("schema")
        );
    }

    #[test]
    fn oversized_or_missing_reports_are_not_read_as_forensics() {
        let temporary = tempfile::tempdir().unwrap();
        assert!(job_debug(temporary.path(), 1, "source").is_err());
        std::fs::create_dir(temporary.path().join("ide-reports")).unwrap();
        let file =
            std::fs::File::create(temporary.path().join("ide-reports/request-1.json")).unwrap();
        file.set_len(4 * 1024 * 1024 + 1).unwrap();
        assert!(
            job_debug(temporary.path(), 1, "source")
                .unwrap_err()
                .contains("bounded")
        );
    }
    #[cfg(unix)]
    #[test]
    fn symlink_report_directory_is_refused() {
        let temporary = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(other.path(), temporary.path().join("ide-reports")).unwrap();
        assert!(job_debug(temporary.path(), 1, "source").is_err());
    }
}

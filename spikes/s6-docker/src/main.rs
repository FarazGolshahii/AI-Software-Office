//! S6: Tier 2 containers through `bollard` against Docker Desktop (security spec §2.2,
//! technical PRD §5.2, plan P4.3).
//!
//! Usage: `s6-docker <workspace dir> [image]`. The image defaults to `busybox:1.37` and is
//! never pulled here: if it is not present locally, only the connection checks run.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use bollard::Docker;
use bollard::errors::Error as DockerError;
use bollard::models::{ContainerCreateBody, HostConfig, NetworkCreateRequest};
use bollard::query_parameters::{
    CreateContainerOptions, KillContainerOptions, ListImagesOptions, LogsOptions,
    RemoveContainerOptions,
};
use futures_util::StreamExt;

const PREFIX: &str = "ai-office-spike";

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let workspace = Path::new(
        args.get(1)
            .context("usage: s6-docker <workspace dir> [image]")?,
    );
    let image = args.get(2).map_or("busybox:1.37", String::as_str);
    std::fs::create_dir_all(workspace)?;

    let t = Instant::now();
    let docker = Docker::connect_with_local_defaults()?;
    let version = docker.version().await?;
    println!(
        "connected in {:.0} ms: engine {} (API {}), {} {}",
        ms(t.elapsed()),
        version.version.unwrap_or_default(),
        version.api_version.unwrap_or_default(),
        version.os.unwrap_or_default(),
        version.kernel_version.unwrap_or_default()
    );
    let info = docker.info().await?;
    println!(
        "host: {}, cgroup {:?} ({:?}), {} CPUs, {:.1} GB",
        info.operating_system.unwrap_or_default(),
        info.cgroup_version,
        info.cgroup_driver,
        info.ncpu.unwrap_or_default(),
        info.mem_total.unwrap_or_default() as f64 / 1e9
    );
    let mut pings = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        docker.ping().await?;
        pings.push(ms(t.elapsed()));
    }
    pings.sort_by(f64::total_cmp);
    println!("ping over the named pipe: p50 {:.2} ms", pings[10]);

    let images = docker
        .list_images(Some(ListImagesOptions::default()))
        .await?;
    if !images
        .iter()
        .any(|i| i.repo_tags.iter().any(|t| t == image))
    {
        println!(
            "image {image} is not present locally: container cases skipped (pulling needs approval)"
        );
        return Ok(());
    }
    cleanup(&docker).await;

    // A. Start-up cost of one sandboxed command.
    let mut samples = Vec::new();
    for i in 0..10 {
        let (_, _, elapsed) = run(
            &docker,
            &format!("{PREFIX}-true-{i}"),
            image,
            "true",
            "none",
            workspace,
        )
        .await?;
        samples.push(ms(elapsed));
    }
    samples.sort_by(f64::total_cmp);
    println!(
        "A. create + start + wait + remove `true`: p50 {:.0} ms, max {:.0} ms",
        samples[5], samples[9]
    );

    // B. --network none: no interface but loopback, no egress.
    let script = "ip -o link | awk -F': ' '{print $2}' | tr '\\n' ' '; \
                  wget -q -T 3 -O /dev/null http://1.1.1.1 && echo EGRESS-OPEN || echo EGRESS-BLOCKED";
    let (code, out, _) = run(
        &docker,
        &format!("{PREFIX}-net"),
        image,
        script,
        "none",
        workspace,
    )
    .await?;
    println!("B. --network none: exit {code}: {out}");

    // C. Limits as the container sees them; read-only root; unprivileged user.
    let script = "echo mem=$(cat /sys/fs/cgroup/memory.max) pids=$(cat /sys/fs/cgroup/pids.max) \
                  cpu=\"$(cat /sys/fs/cgroup/cpu.max)\" uid=$(id -u); \
                  touch /probe 2>/dev/null && echo ROOT-WRITABLE || echo ROOT-READONLY";
    let (code, out, _) = run(
        &docker,
        &format!("{PREFIX}-limits"),
        image,
        script,
        "none",
        workspace,
    )
    .await?;
    println!("C. limits: exit {code}: {out}");

    // D. The workspace bind mount is writable and visible on the host.
    let marker = workspace.join("from-container.txt");
    let _ = std::fs::remove_file(&marker);
    let (code, out, _) = run(
        &docker,
        &format!("{PREFIX}-bind"),
        image,
        "echo written-in-container > /workspace/from-container.txt && echo WROTE",
        "none",
        workspace,
    )
    .await?;
    println!(
        "D. workspace bind: exit {code}: {out}; host sees the file: {}",
        marker.exists()
    );

    // E. Fork bomb: --pids-limit caps it; then SIGKILL the container. Only `sleep` forks;
    // the shell keeps itself alive with a builtin loop, and the processes are counted from
    // outside (`docker top`), because inside the container nothing more can fork.
    let name = format!("{PREFIX}-forkbomb");
    // busybox sh exits when a fork fails, so the bomb runs in a subshell that may die while
    // the main shell (PID 1) survives with its orphaned children.
    let script = "( i=0; while [ $i -lt 400 ]; do sleep 300 & i=$((i+1)); done ) 2>/dev/null; while :; do :; done";
    create(&docker, &name, image, script, "none", workspace).await?;
    docker.start_container(&name, None).await?;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let state = docker
        .inspect_container(&name, None)
        .await?
        .state
        .unwrap_or_default();
    if state.running == Some(true) {
        let top = docker.top_processes(&name, None).await?;
        let processes = top.processes.map_or(0, |p| p.len());
        let t = Instant::now();
        docker
            .kill_container(
                &name,
                Some(KillContainerOptions {
                    signal: "SIGKILL".into(),
                }),
            )
            .await?;
        let code = wait(&docker, &name).await?;
        println!(
            "E. fork bomb: {processes} processes in the container (limit 256); SIGKILL to exit {code} in {:.0} ms",
            ms(t.elapsed())
        );
    } else {
        let out = logs(&docker, &name).await?;
        println!(
            "E. fork bomb: the container stopped by itself (exit {:?}): {out}",
            state.exit_code
        );
    }
    remove(&docker, &name).await?;

    // F. Memory bomb: 1.5 GB in a shell variable against --memory=1g.
    let name = format!("{PREFIX}-membomb");
    create(
        &docker,
        &name,
        image,
        "x=$(head -c 1500000000 /dev/zero | tr '\\0' a); echo survived ${#x}",
        "none",
        workspace,
    )
    .await?;
    let t = Instant::now();
    docker.start_container(&name, None).await?;
    let code = wait(&docker, &name).await?;
    let state = docker
        .inspect_container(&name, None)
        .await?
        .state
        .unwrap_or_default();
    println!(
        "F. memory bomb: exit {code} after {:.1} s, OOM-killed {:?}",
        t.elapsed().as_secs_f64(),
        state.oom_killed
    );
    remove(&docker, &name).await?;

    // G. An internal network (the planned home for installs behind an allowlist proxy).
    let network = format!("{PREFIX}-internal");
    docker
        .create_network(NetworkCreateRequest {
            name: network.clone(),
            internal: Some(true),
            ..Default::default()
        })
        .await?;
    let script = "wget -q -T 3 -O /dev/null http://1.1.1.1 && echo EGRESS-OPEN || echo EGRESS-BLOCKED; \
                  nslookup -timeout=2 registry.npmjs.org >/dev/null 2>&1 && echo DNS-OPEN || echo DNS-BLOCKED";
    let (code, out, _) = run(
        &docker,
        &format!("{PREFIX}-internal-net"),
        image,
        script,
        &network,
        workspace,
    )
    .await?;
    println!("G. internal network: exit {code}: {out}");
    docker.remove_network(&network).await?;
    Ok(())
}

/// The sandbox settings from the security spec §2.2.
fn host_config(network: &str, workspace: &Path) -> HostConfig {
    HostConfig {
        network_mode: Some(network.to_owned()),
        memory: Some(1024 << 20),
        memory_swap: Some(1024 << 20),
        nano_cpus: Some(2_000_000_000),
        pids_limit: Some(256),
        readonly_rootfs: Some(true),
        cap_drop: Some(vec!["ALL".into()]),
        security_opt: Some(vec!["no-new-privileges".into()]),
        tmpfs: Some(HashMap::from([("/tmp".into(), "rw,size=64m".into())])),
        binds: Some(vec![format!("{}:/workspace:rw", workspace.display())]),
        ..Default::default()
    }
}

async fn create(
    docker: &Docker,
    name: &str,
    image: &str,
    script: &str,
    network: &str,
    workspace: &Path,
) -> Result<()> {
    let body = ContainerCreateBody {
        image: Some(image.to_owned()),
        cmd: Some(vec!["sh".into(), "-c".into(), script.to_owned()]),
        user: Some("65534:65534".into()),
        working_dir: Some("/workspace".into()),
        host_config: Some(host_config(network, workspace)),
        ..Default::default()
    };
    let options = CreateContainerOptions {
        name: Some(name.to_owned()),
        ..Default::default()
    };
    docker.create_container(Some(options), body).await?;
    Ok(())
}

async fn wait(docker: &Docker, name: &str) -> Result<i64> {
    let mut stream = docker.wait_container(name, None);
    match stream.next().await {
        Some(Ok(response)) => Ok(response.status_code),
        Some(Err(DockerError::DockerContainerWaitError { code, .. })) => Ok(code),
        Some(Err(e)) => Err(e.into()),
        None => Ok(-1),
    }
}

async fn logs(docker: &Docker, name: &str) -> Result<String> {
    let options = LogsOptions {
        stdout: true,
        stderr: true,
        ..Default::default()
    };
    let mut stream = docker.logs(name, Some(options));
    let mut text = String::new();
    while let Some(chunk) = stream.next().await {
        text.push_str(&chunk?.to_string());
    }
    Ok(text.replace('\n', " "))
}

async fn remove(docker: &Docker, name: &str) -> Result<()> {
    let options = RemoveContainerOptions {
        force: true,
        ..Default::default()
    };
    docker.remove_container(name, Some(options)).await?;
    Ok(())
}

/// Runs one command to completion and removes the container: (exit code, output, elapsed).
async fn run(
    docker: &Docker,
    name: &str,
    image: &str,
    script: &str,
    network: &str,
    workspace: &Path,
) -> Result<(i64, String, Duration)> {
    let t = Instant::now();
    create(docker, name, image, script, network, workspace).await?;
    docker.start_container(name, None).await?;
    let code = wait(docker, name).await?;
    let out = logs(docker, name).await?;
    remove(docker, name).await?;
    Ok((code, out.trim().to_owned(), t.elapsed()))
}

/// Removes leftovers from an earlier, interrupted run.
async fn cleanup(docker: &Docker) {
    for suffix in [
        "net",
        "limits",
        "bind",
        "forkbomb",
        "membomb",
        "internal-net",
    ] {
        let _ = remove(docker, &format!("{PREFIX}-{suffix}")).await;
    }
    for i in 0..10 {
        let _ = remove(docker, &format!("{PREFIX}-true-{i}")).await;
    }
    let _ = docker.remove_network(&format!("{PREFIX}-internal")).await;
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

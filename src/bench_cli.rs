use serde::Serialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

#[derive(Debug, Serialize)]
pub struct BenchReport {
    pub url: String,
    pub concurrency: usize,
    pub duration_secs: f64,
    pub total_requests: u64,
    pub success_2xx: u64,
    pub errors: u64,
    pub requests_per_sec: f64,
    pub throughput_mb_per_sec: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

pub async fn run_http_bench(
    url: String,
    concurrency: usize,
    duration_secs: u64,
    accept_header: Option<String>,
    json_output: bool,
) -> anyhow::Result<BenchReport> {
    let client = reqwest::Client::builder()
        .pool_max_idle_per_host(concurrency.max(64))
        .timeout(Duration::from_secs(30))
        .build()?;

    // Quick 3-request warmup so TCP/TLS pools settle before timing
    for _ in 0..3 {
        let mut req = client.get(&url);
        if let Some(ref acc) = accept_header {
            req = req.header(reqwest::header::ACCEPT, acc);
        }
        let _ = req.send().await;
    }

    let start = Instant::now();
    let deadline = start + Duration::from_secs(duration_secs.max(1));

    let ok_count = Arc::new(AtomicU64::new(0));
    let err_count = Arc::new(AtomicU64::new(0));
    let total_bytes = Arc::new(AtomicU64::new(0));
    let all_latencies_us: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));

    let mut handles = Vec::with_capacity(concurrency.max(1));
    for i in 0..concurrency.max(1) {
        let client = client.clone();
        let url_base = url.clone();
        let accept = accept_header.clone();
        let ok_count = ok_count.clone();
        let err_count = err_count.clone();
        let total_bytes = total_bytes.clone();
        let all_latencies = all_latencies_us.clone();

        handles.push(tokio::spawn(async move {
            let mut local_lat = Vec::with_capacity(2048);
            let mut seq: u64 = 0;
            while Instant::now() < deadline {
                // Replace `{seq}` placeholder if present (for unique cold-miss URL testing!)
                let target_url = if url_base.contains("{seq}") {
                    let id = (i as u64) * 1_000_000 + seq;
                    seq += 1;
                    url_base.replace("{seq}", &id.to_string())
                } else {
                    url_base.clone()
                };

                let t0 = Instant::now();
                let mut req = client.get(&target_url);
                if let Some(ref acc) = accept {
                    req = req.header(reqwest::header::ACCEPT, acc);
                }

                match req.send().await {
                    Ok(resp) => {
                        let status = resp.status();
                        match resp.bytes().await {
                            Ok(b) if status.is_success() => {
                                local_lat.push(t0.elapsed().as_micros() as u64);
                                ok_count.fetch_add(1, Ordering::Relaxed);
                                total_bytes.fetch_add(b.len() as u64, Ordering::Relaxed);
                            }
                            _ => {
                                err_count.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                    Err(_) => {
                        err_count.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            all_latencies.lock().await.extend(local_lat);
        }));
    }

    for h in handles {
        let _ = h.await;
    }

    let elapsed = start.elapsed().as_secs_f64().max(0.001);
    let ok = ok_count.load(Ordering::Relaxed);
    let errs = err_count.load(Ordering::Relaxed);
    let total = ok + errs;
    let bytes = total_bytes.load(Ordering::Relaxed);

    let mut lats = all_latencies_us.lock().await;
    lats.sort_unstable();

    let pct = |p: f64| -> f64 {
        if lats.is_empty() {
            return 0.0;
        }
        let idx = (((lats.len() - 1) as f64) * p).round() as usize;
        lats[idx.min(lats.len() - 1)] as f64 / 1000.0
    };

    let report = BenchReport {
        url,
        concurrency,
        duration_secs: elapsed,
        total_requests: total,
        success_2xx: ok,
        errors: errs,
        requests_per_sec: ok as f64 / elapsed,
        throughput_mb_per_sec: (bytes as f64 / (1024.0 * 1024.0)) / elapsed,
        p50_ms: pct(0.50),
        p95_ms: pct(0.95),
        p99_ms: pct(0.99),
        max_ms: pct(1.00),
    };

    if json_output {
        println!("{}", serde_json::to_string(&report)?);
    } else {
        println!("URL:          {}", report.url);
        println!("Concurrency:  {}", report.concurrency);
        println!("Duration:     {:.2}s", report.duration_secs);
        println!(
            "Requests:     {} total ({} 2xx, {} errors)",
            report.total_requests, report.success_2xx, report.errors
        );
        println!(
            "Throughput:   {:.1} req/s ({:.2} MiB/s)",
            report.requests_per_sec, report.throughput_mb_per_sec
        );
        println!(
            "Latency:      p50={:.2}ms  p95={:.2}ms  p99={:.2}ms  max={:.2}ms",
            report.p50_ms, report.p95_ms, report.p99_ms, report.max_ms
        );
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_run_http_bench_against_local_listener() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 512];
                    let _ = sock.read(&mut buf).await;
                    let _ = sock
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                        .await;
                });
            }
        });

        let report_json = run_http_bench(
            format!("http://{addr}/"),
            1,
            1,
            Some("image/webp".into()),
            true,
        )
        .await
        .unwrap();
        assert!(report_json.total_requests >= 1);
        assert!(report_json.success_2xx >= 1);

        let report_text = run_http_bench(format!("http://{addr}/"), 1, 1, None, false)
            .await
            .unwrap();
        assert!(report_text.total_requests >= 1);
    }
}

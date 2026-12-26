use super::*;

const NEW: &[(&str, i32, bool, &str)] = &[
    (ZH, 11, false, "请先选择目标区域"),
    (ZH, 12, true, "任务完成，耗时 8 秒。"),
    (ZH, 13, false, "共享设置\n允许访问"),
    (ZH, 14, true, "下载进度：75%"),
    (ZH, 15, false, "今天 09:45，星期三"),
    (ZH, 16, true, "是否覆盖文件？\n保留两者"),
    (EN, 11, true, "Search in folder"),
    (EN, 12, false, "Zoom: 125%"),
    (EN, 13, true, "Desktop 2\nSwitch display"),
    (EN, 14, false, "Move to trash?"),
    (EN, 15, true, "Page 5 of 19"),
    (EN, 16, false, "Options\nShow cursor"),
    (ZH, 11, true, "显示器 HDMI 2"),
    (ZH, 12, false, "名称：photo_08.jpg"),
    (ZH, 13, true, "画布 640 x 480\n单位 px"),
    (ZH, 14, false, "查找 Ctrl + F"),
    (ZH, 15, true, "已用 1.5 GB，共 8 GB"),
    (ZH, 16, false, "复制链接\nCopy link"),
    (ZH, 18, false, "区域截图，倒计时 5 秒"),
    (ZH, 20, true, "网络连接已断开。"),
    (ZH, 22, false, "移动到回收站？\n稍后处理"),
    (ZH, 24, true, "价格：￥89.50"),
    (ZH, 28, false, "设置已更新！"),
    (ZH, 32, true, "项目管理\n我的任务"),
    (EN, 18, true, "Brightness 60%"),
    (EN, 20, false, "Export as PDF"),
    (EN, 22, true, "Last modified\nMay 14, 2025"),
    (EN, 24, false, "Ready to print?"),
    (EN, 28, true, "Disk space: 64 GB"),
    (EN, 32, false, "Privacy settings\nManage access"),
    (ZH, 18, true, "格式：JPEG 图片"),
    (ZH, 20, false, "打开文件 Alt + O"),
    (ZH, 22, true, "语言 Language\n自动 Auto"),
    (ZH, 24, false, "上传完成 25 MB"),
    (ZH, 28, true, "同步时间 10:30 AM"),
    (ZH, 32, false, "菜单 Menu\n退出 Exit"),
];

fn bilinear(src: &[u8], w: usize, h: usize, scale: usize) -> Vec<u8> {
    let d = 2 * scale;
    let axis = |pos: usize, len: usize| {
        let n = (2 * pos + 1).saturating_sub(scale);
        let i = n / d;
        (i, (i + 1).min(len - 1), n % d)
    };
    let mut dst = vec![0; w * h * scale * scale * 4];
    for (y, row) in dst.chunks_exact_mut(w * scale * 4).enumerate() {
        let (top, bottom, fy) = axis(y, h);
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (left, right, fx) = axis(x, w);
            for (c, v) in pixel[..3].iter_mut().enumerate() {
                let mix = |r| {
                    src[(r * w + left) * 4 + c] as usize * (d - fx)
                        + src[(r * w + right) * 4 + c] as usize * fx
                };
                *v = ((mix(top) * (d - fy) + mix(bottom) * fy + d * d / 2) / (d * d)) as u8;
            }
        }
    }
    dst
}

#[test]
fn pixel_centers_and_edges() {
    let out = bilinear(&[0, 255, 40, 12, 200, 55, 40, 9], 2, 1, 2);
    let row = [
        0, 255, 40, 0, 50, 205, 40, 0, 150, 105, 40, 0, 200, 55, 40, 0,
    ];
    assert_eq!(out, row.repeat(2));
    let out = bilinear(&[0, 0, 0, 0, 90, 90, 90, 0], 1, 2, 3);
    assert_eq!(
        out.iter().step_by(12).copied().collect::<Vec<_>>(),
        [0, 0, 30, 60, 90, 90]
    );
}

fn compare(name: &str, samples: &[(&str, i32, bool, &str)], scales: &[u32]) -> u32 {
    let mut totals = vec![[(0usize, 0usize, 0usize); 3]; scales.len()];
    let mut times = vec![Vec::new(); scales.len()];
    for (index, &(tag, px, dark, expected)) in samples.iter().enumerate() {
        let input = render(expected, px, dark);
        let mut distances = vec![[0; 3]; scales.len()];
        for step in 0..scales.len() {
            let i = (index + step) % scales.len();
            let scale = scales[i];
            let start = Instant::now();
            let enlarged;
            let pixels = if scale == 1 {
                &input
            } else {
                enlarged = bilinear(&input, W as usize, H as usize, scale as usize);
                &enlarged
            };
            let result = recognize(W * scale, H * scale, pixels, tag).unwrap();
            let plain = result.plain_text();
            let us = start.elapsed().as_micros();
            times[i].push(us);
            let compact = |s: &str| s.split_whitespace().collect::<String>();
            let reference = compact(expected);
            let diagnostic = compact(&result.text);
            for (j, (a, b)) in [
                (expected, result.text.as_str()),
                (expected, plain.as_str()),
                (reference.as_str(), diagnostic.as_str()),
            ]
            .into_iter()
            .enumerate()
            {
                let distance = edits(a, b);
                distances[i][j] = distance;
                let (hits, errors, chars) = &mut totals[i][j];
                *hits += usize::from(a == b);
                *errors += distance;
                *chars += a.chars().count();
            }
            println!(
                "{name} {index} {px}px dark={dark} {expected:?} {scale}x raw={:?} plain={plain:?} edits={:?} {us}us",
                result.text, distances[i]
            );
        }
        for i in 1..scales.len() {
            if distances[i][0] > distances[0][0] || distances[i][1] > distances[0][1] {
                println!(
                    "regression {name} {index} {}x {expected:?} {:?} -> {:?}",
                    scales[i], distances[0], distances[i]
                );
            }
        }
    }
    for (i, &scale) in scales.iter().enumerate() {
        times[i].sort_unstable();
        let percentile = |p: usize| times[i][(p * samples.len()).div_ceil(100) - 1];
        println!(
            "summary {name} n={} {scale}x raw/plain/diagnostic (hits,edits,chars)={:?} P50={}us P95={}us extra_bgrx={}B",
            samples.len(),
            totals[i],
            percentile(50),
            percentile(95),
            if scale == 1 {
                0
            } else {
                W * H * 4 * scale * scale
            }
        );
    }
    let best = (1..scales.len())
        .min_by_key(|&i| {
            let (hits, errors, _) = totals[i][1];
            (errors, std::cmp::Reverse(hits), scales[i])
        })
        .unwrap();
    scales[best]
}

#[test]
#[ignore = "paired offline OCR measurement, not an accuracy assertion"]
fn interpolation_comparison() {
    let scale = compare("dev", DEV, &[1, 2, 3]);
    println!("fixed candidate {scale}x");
    let pair = [1, scale];
    compare("holdout", HOLDOUT, &pair);
    let groups = [
        "small-zh",
        "small-en",
        "small-mixed",
        "normal-zh",
        "normal-en",
        "normal-mixed",
    ];
    assert_eq!(NEW.len(), groups.len() * 6);
    for (name, samples) in groups.into_iter().zip(NEW.as_chunks::<6>().0) {
        compare(name, samples, &pair);
    }
}

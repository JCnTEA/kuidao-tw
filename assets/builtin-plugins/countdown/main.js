function clean(value, max) {
    const text = String(value ?? "").replace(/[\x00-\x1f\x7f-\x9f]/g, "").trim();
    return [...text].slice(0, max).join("") || "倒數計時";
}

function targetSecond(dateText, timeText, offsetMinutes) {
    const date = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(dateText ?? ""));
    const time = /^(\d{2}):(\d{2})$/.exec(String(timeText ?? ""));
    if (!date || !time) return null;
    const [year, month, day] = date.slice(1).map(Number);
    const [hour, minute] = time.slice(1).map(Number);
    if (month < 1 || month > 12 || day < 1 || day > 31 ||
        hour < 0 || hour > 23 || minute < 0 || minute > 59) return null;
    const utc = Date.UTC(year, month - 1, day, hour, minute);
    const check = new Date(utc);
    if (check.getUTCFullYear() !== year ||
        check.getUTCMonth() !== month - 1 ||
        check.getUTCDate() !== day ||
        check.getUTCHours() !== hour ||
        check.getUTCMinutes() !== minute) return null;
    // 設定是使用者牆鐘時間，換算成 Unix 秒。
    return Math.floor(utc / 1000) - (offsetMinutes || 0) * 60;
}

function refresh({settings, now, tz}) {
    const title = clean(settings.title, 20);
    const done = clean(settings.done || "時間到", 12);
    const targetAt = targetSecond(settings.date, settings.time, tz?.offset_minutes || 0);
    if (targetAt === null) {
        return {
            status: {
                state: "idle",
                label: title,
                summary: "請設定有效的日期與時間"
            }
        };
    }

    const seconds = Math.floor(now / 1000);
    const running = targetAt > seconds;
    const format = settings.format === "HH:mm:ss" ? "HH:mm:ss" : "d天 HH:mm";
    const countdown = {
        label: title,
        target_at: targetAt,
        format,
        done_label: done
    };

    return {
        status: {
            state: running ? "running" : "idle",
            label: title,
            summary: running ? undefined : done,
            countdown
        },
        pinned: {
            text: [...title].slice(0, 12).join(""),
            value: {countdown},
            icon: "clock"
        },
        next_refresh_at: running ? targetAt : undefined
    };
}

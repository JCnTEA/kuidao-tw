const DAY = 86400;

function clean(value, max) {
    const text = String(value ?? "").replace(/[\x00-\x1f\x7f-\x9f]/g, "").trim();
    return [...text].slice(0, max).join("") || "倒數計時";
}

// 使用者輸入的牆鐘日期與時間，換算成 Unix 秒。時間可只到分，也可帶秒。
function wallClock(dateText, timeText, offsetMinutes) {
    const date = /^(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})$/.exec(String(dateText ?? "").trim());
    const time = /^(\d{1,2}):(\d{1,2})(?::(\d{1,2}))?$/.exec(String(timeText ?? "").trim());
    if (!date || !time) return null;
    const [year, month, day] = date.slice(1).map(Number);
    const [hour, minute, second = 0] = time.slice(1).map((part) => (part === undefined ? 0 : Number(part)));
    if (month < 1 || month > 12 || day < 1 || day > 31 ||
        hour < 0 || hour > 23 || minute < 0 || minute > 59 || second < 0 || second > 59) return null;
    const utc = Date.UTC(year, month - 1, day, hour, minute, second);
    const check = new Date(utc);
    if (check.getUTCFullYear() !== year ||
        check.getUTCMonth() !== month - 1 ||
        check.getUTCDate() !== day ||
        check.getUTCHours() !== hour ||
        check.getUTCMinutes() !== minute ||
        check.getUTCSeconds() !== second) return null;
    return Math.floor(utc / 1000) - (offsetMinutes || 0) * 60;
}

// Unix 秒轉回使用者看的日期與時間。
function stamp(seconds, offsetMinutes) {
    const local = new Date((seconds + (offsetMinutes || 0) * 60) * 1000);
    const pad = (value) => String(value).padStart(2, "0");
    return {
        date: `${local.getUTCFullYear()}-${pad(local.getUTCMonth() + 1)}-${pad(local.getUTCDate())}`,
        time: `${pad(local.getUTCHours())}:${pad(local.getUTCMinutes())}`,
    };
}

function storedTarget(input) {
    const value = Number(input.storage?.target_at);
    return Number.isFinite(value) && value > 0 ? Math.floor(value) : null;
}

function offsetOf(input) {
    const stored = Number(input.storage?.tz_offset);
    if (Number.isFinite(stored)) return stored;
    const live = Number(input.tz?.offset_minutes);
    return Number.isFinite(live) ? live : 0;
}

// 島上按過「套用」之後以儲存的目標時間為準，沒動過就跟清單設定走。
function targetOf(input) {
    const saved = storedTarget(input);
    if (saved !== null) return saved;
    return wallClock(input.settings.date, input.settings.time, offsetOf(input));
}

function view(input, targetAt) {
    const title = clean(input.settings.title, 20);
    const done = clean(input.settings.done || "時間到", 12);
    const offset = offsetOf(input);
    const seconds = Math.floor(Number(input.now ?? Date.now()) / 1000);
    const running = targetAt !== null && targetAt > seconds;
    const format = input.settings.format === "HH:mm:ss" ? "HH:mm:ss" : "d天 HH:mm";
    const shown = targetAt === null
        ? {date: String(input.settings.date ?? ""), time: String(input.settings.time ?? "")}
        : stamp(targetAt, offset);
    const countdown = targetAt === null ? undefined : {
        label: title,
        target_at: targetAt,
        format,
        done_label: done,
    };
    const status = {
        state: running ? "running" : "idle",
        label: title,
        summary: targetAt === null ? "請設定有效的日期與時間" : (running ? "改完按「套用」" : done),
        fields: [
            {key: "date", label: "日期", value: shown.date, max: 10},
            {key: "time", label: "時間", value: shown.time, max: 8},
        ],
        actions: [
            {id: "apply", label: "套用"},
            {id: "plus_min", label: "＋1 分"},
            {id: "plus_hour", label: "＋1 時"},
            {id: "plus_day", label: "＋1 天"},
        ],
    };
    if (countdown) status.countdown = countdown;
    const out = {
        status,
        storage: {tz_offset: offset},
        next_refresh_at: running ? targetAt : undefined,
    };
    if (targetAt !== null) {
        out.storage.target_at = targetAt;
        out.pinned = {
            text: [...title].slice(0, 12).join(""),
            value: {countdown},
            icon: "clock",
        };
    }
    return out;
}

function refresh(input) {
    return view(input, targetOf(input));
}

function action(input) {
    const id = String(input.action?.id ?? "");
    const current = targetOf(input);
    const form = input.action?.form ?? {};
    let next = current;
    if (id === "apply") {
        const typed = wallClock(form.date, form.time, offsetOf(input));
        if (typed !== null) next = typed;
    } else if (id === "plus_day" && current !== null) {
        next = current + DAY;
    } else if (id === "plus_min" && current !== null) {
        next = current + 60;
    } else if (id === "plus_hour" && current !== null) {
        next = current + 3600;
    }
    return view(input, next);
}
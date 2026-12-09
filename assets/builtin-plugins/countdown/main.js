const DAY = 86400;

function clean(value, max, fallback) {
    const text = String(value ?? "").replace(/[\x00-\x1f\x7f-\x9f]/g, "").trim();
    return [...text].slice(0, max).join("") || fallback;
}

function modeOf(input) {
    return input.settings?.mode === "down" ? "down" : "up";
}

function nowSeconds(input) {
    const value = Number(input.now);
    if (Number.isFinite(value)) return Math.floor(value / 1000);
    return Math.floor(Date.now() / 1000);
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

function offsetOf(input) {
    const stored = Number(input.storage?.tz_offset);
    if (Number.isFinite(stored)) return stored;
    const live = Number(input.tz?.offset_minutes);
    return Number.isFinite(live) ? live : 0;
}

// 只換掉指定的鍵，其餘私有數據原樣帶回去，換模式也不會洗掉另一邊的進度。
function withStorage(input, patch) {
    const out = {};
    const base = input.storage ?? {};
    for (const key of Object.keys(base)) {
        if (base[key] !== null && base[key] !== undefined) out[key] = base[key];
    }
    for (const key of Object.keys(patch)) {
        if (patch[key] === null || patch[key] === undefined) delete out[key];
        else out[key] = patch[key];
    }
    return out;
}

// 正計時的狀態：started_at 是起算點，stopped_at 有值代表停在那一刻。
// 兩者相同就是剛重置、停在 00:00。
function timerOf(input) {
    const started = Math.floor(Number(input.storage?.started_at));
    if (!Number.isFinite(started) || started <= 0) return null;
    const stopped = Math.floor(Number(input.storage?.stopped_at));
    if (Number.isFinite(stopped) && stopped >= started) return {started_at: started, stopped_at: stopped};
    return {started_at: started, stopped_at: null};
}

function elapsedOf(timer, now) {
    if (!timer) return 0;
    return Math.max(0, (timer.stopped_at ?? now) - timer.started_at);
}

function clockText(seconds) {
    const pad = (value) => String(value).padStart(2, "0");
    return seconds >= 3600
        ? `${Math.floor(seconds / 3600)}:${pad(Math.floor(seconds / 60) % 60)}:${pad(seconds % 60)}`
        : `${pad(Math.floor(seconds / 60))}:${pad(seconds % 60)}`;
}

function storedTarget(input) {
    const value = Number(input.storage?.target_at);
    return Number.isFinite(value) && value > 0 ? Math.floor(value) : null;
}

// 島上按過「套用」之後以儲存的目標時間為準，沒動過就跟清單設定走。
function targetOf(input) {
    const saved = storedTarget(input);
    if (saved !== null) return saved;
    return wallClock(input.settings.date, input.settings.time, offsetOf(input));
}

// 正計時：從零往上數，島上每秒走一次，可以暫停、重置。
function upView(input, timer) {
    const now = nowSeconds(input);
    const title = clean(input.settings.title, 20, "專注");
    const running = timer !== null && timer.stopped_at === null;
    const elapsed = elapsedOf(timer, now);
    const shown = timer === null
        ? {started_at: now, stopped_at: now}
        : {started_at: timer.started_at, stopped_at: timer.stopped_at};
    const summary = running
        ? "計時中，島上每秒更新"
        : elapsed > 0 ? `已暫停 ${clockText(elapsed)}` : "按「開始」從零計時";
    const status = {
        state: running ? "running" : "idle",
        label: title,
        summary,
        timer: [{
            label: running ? "計時中" : "計時",
            started_at: shown.started_at,
            stopped_at: shown.stopped_at,
            format: "MM:SS",
        }],
        actions: [
            {id: "start", label: running ? "暫停" : elapsed > 0 ? "繼續" : "開始"},
            {id: "reset", label: "重置"},
        ],
    };
    return {
        status,
        storage: withStorage(input, {
            started_at: shown.started_at,
            stopped_at: shown.stopped_at,
            tz_offset: offsetOf(input),
        }),
        pinned: {
            text: [...title].slice(0, 12).join(""),
            value: {
                timer: {
                    started_at: shown.started_at,
                    stopped_at: shown.stopped_at,
                    format: "MM:SS",
                },
            },
            icon: "clock",
        },
    };
}

// 倒數：指定一個牆鐘時間，往下數到 0 為止。
function downView(input, targetAt) {
    const title = clean(input.settings.title, 20, "倒數");
    const done = clean(input.settings.done, 12, "時間到");
    const offset = offsetOf(input);
    const seconds = nowSeconds(input);
    const running = targetAt !== null && targetAt > seconds;
    const format = input.settings.format === "HH:mm:ss" ? "HH:mm:ss" : "d天 HH:mm";
    const shown = targetAt === null
        ? {date: String(input.settings.date ?? ""), time: String(input.settings.time ?? "")}
        : stamp(targetAt, offset);
    const status = {
        state: running ? "running" : "idle",
        label: title,
        summary: targetAt === null ? "請設定有效的日期與時間" : running ? "改完按「套用」" : done,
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
    const patch = {tz_offset: offset};
    if (targetAt !== null) {
        status.countdown = {
            label: title,
            target_at: targetAt,
            format,
            done_label: done,
        };
        patch.target_at = targetAt;
    }
    const out = {status, storage: withStorage(input, patch)};
    if (running) out.next_refresh_at = targetAt;
    if (targetAt !== null) {
        out.pinned = {
            text: [...title].slice(0, 12).join(""),
            value: {countdown: {target_at: targetAt, format}},
            icon: "clock",
        };
    }
    return out;
}

function refresh(input) {
    if (modeOf(input) === "up") return upView(input, timerOf(input));
    return downView(input, targetOf(input));
}

function action(input) {
    const id = String(input.action?.id ?? "");
    const now = nowSeconds(input);
    if (modeOf(input) === "up") {
        const timer = timerOf(input);
        if (id === "reset") return upView(input, {started_at: now, stopped_at: now});
        if (id === "start") {
            if (timer !== null && timer.stopped_at === null) {
                // 暫停：停在按下那一刻，秒數不再跳。
                return upView(input, {
                    started_at: timer.started_at,
                    stopped_at: Math.max(now, timer.started_at),
                });
            }
            // 開始或繼續：把已經走過的秒數往前挪，接上去不會歸零。
            const elapsed = elapsedOf(timer, now);
            return upView(input, {started_at: Math.max(0, now - elapsed), stopped_at: null});
        }
        return upView(input, timer);
    }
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
    return downView(input, next);
}
const DAY = 86400;
// 第一次打開先給五分鐘，之後沿用上一輪的長度。
const DEFAULT_DURATION = 300;

function clean(value, max, fallback) {
    const text = String(value ?? "").replace(/[\x00-\x1f\x7f-\x9f]/g, "").trim();
    return [...text].slice(0, max).join("") || fallback;
}

function modeOf(input) {
    return input.settings?.mode === "down" ? "down" : "up";
}

// 倒數有兩種：時長（像手機計時器）與指定日期時間（倒數到某一天）。
function downKind(input) {
    return input.settings?.down_kind === "date" ? "date" : "duration";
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

function positive(input, key) {
    const value = Math.floor(Number(input.storage?.[key]));
    return Number.isFinite(value) && value > 0 ? value : null;
}

function pad2(value) {
    return String(value).padStart(2, "0");
}

// 手機計時器的樣子：不滿一小時 05:00，滿一小時 1:05:00。
function clockText(seconds) {
    if (seconds >= 3600) {
        return `${Math.floor(seconds / 3600)}:${pad2(Math.floor(seconds / 60) % 60)}:${pad2(seconds % 60)}`;
    }
    return `${pad2(Math.floor(seconds / 60))}:${pad2(seconds % 60)}`;
}

function splitDuration(total) {
    return {
        hours: Math.floor(total / 3600),
        minutes: Math.floor(total / 60) % 60,
        seconds: total % 60,
    };
}

function parsePart(text, max) {
    const digits = String(text ?? "").replace(/\D/g, "").slice(0, 2);
    if (!digits) return 0;
    return Math.min(max, Number(digits) || 0);
}

// —— 正計時：從零往上數，島上每秒走一次，可以暫停、重置 ——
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

function upView(input, timer) {
    const now = nowSeconds(input);
    const title = clean(input.settings?.title, 20, "專注");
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

// —— 倒數（時長）：設定時分秒，按開始就往下數，可以暫停、繼續、取消 ——
function durationState(input, now) {
    const end = positive(input, "d_end");
    const left = positive(input, "d_left");
    if (end !== null && end > now) return {kind: "running", end, total: end - now};
    if (end !== null) return {kind: "done", end};
    if (left !== null) return {kind: "paused", left, total: left};
    return {kind: "setup", total: positive(input, "d_total") ?? DEFAULT_DURATION};
}

function durationPinned(title, view) {
    if (view.kind === "running" || view.kind === "done") {
        return {text: title, value: {countdown: {target_at: view.end, format: "MM:SS"}}, icon: "clock"};
    }
    if (view.kind === "paused") {
        return {text: `${title} ${clockText(view.left)}`, icon: "clock"};
    }
    return null;
}

function durationView(input, now) {
    const title = clean(input.settings?.title, 20, "倒數");
    const doneLabel = clean(input.settings?.done, 12, "時間到");
    const state = durationState(input, now);
    const base = {tz_offset: offsetOf(input)};

    if (state.kind === "running") {
        const total = positive(input, "d_total") ?? state.total;
        const status = {
            state: "running",
            label: title,
            summary: "倒數中，島上每秒更新",
            countdown: [{label: title, target_at: state.end, format: "MM:SS", done_label: doneLabel}],
            metrics: [{label: "一輪", value: clockText(Math.max(total, state.total))}],
            actions: [
                {id: "pause", label: "暫停"},
                {id: "plus1", label: "＋1 分"},
                {id: "cancel", label: "取消"},
            ],
        };
        return {
            status,
            storage: withStorage(input, {...base, d_end: state.end, d_left: null, d_done: null}),
            pinned: durationPinned(title, state),
            next_refresh_at: state.end,
        };
    }

    if (state.kind === "paused") {
        const status = {
            state: "paused",
            label: title,
            summary: "已暫停，按「繼續」接著倒數",
            metrics: [
                {label: "剩餘", value: clockText(state.left)},
                {label: "一輪", value: clockText(positive(input, "d_total") ?? state.left)},
            ],
            actions: [
                {id: "resume", label: "繼續"},
                {id: "plus1", label: "＋1 分"},
                {id: "cancel", label: "取消"},
            ],
        };
        return {
            status,
            storage: withStorage(input, {...base, d_end: null, d_left: state.left}),
            pinned: durationPinned(title, state),
        };
    }

    if (state.kind === "done") {
        const status = {
            state: "succeeded",
            label: title,
            summary: "這一輪已經結束",
            countdown: [{label: title, target_at: state.end, format: "MM:SS", done_label: doneLabel}],
            alert: `${doneLabel}，要再計一次就按「再一次」`,
            actions: [
                {id: "again", label: "再一次"},
                {id: "dismiss", label: "關閉"},
            ],
        };
        return {
            status,
            storage: withStorage(input, {...base, d_end: null, d_left: null, d_done: state.end}),
            pinned: durationPinned(title, state),
        };
    }

    // 還沒開始：三格時分秒，像手機計時器拉好時長再按開始。
    const total = state.total || 0;
    const parts = splitDuration(total);
    const status = {
        state: "idle",
        label: title,
        summary: total > 0 ? `已選 ${clockText(total)}，按「開始」倒數` : "設定時分秒，再按「開始」",
        fields: [
            {key: "hours", label: "時", value: String(parts.hours), max: 2},
            {key: "minutes", label: "分", value: String(parts.minutes), max: 2},
            {key: "seconds", label: "秒", value: String(parts.seconds), max: 2},
        ],
        actions: [
            {id: "start", label: "開始"},
            {id: "quick5", label: "5 分"},
            {id: "quick15", label: "15 分"},
            {id: "quick30", label: "30 分"},
        ],
    };
    return {
        status,
        storage: withStorage(input, {...base, d_end: null, d_left: null, d_done: null, d_total: total}),
        // 還沒開始也要有一張卡，島上點開就是時分秒與「開始」，不然整個插件在島上等於不存在。
        pinned: {
            text: [...title].slice(0, 12).join(""),
            value: clockText(total),
            icon: "clock",
        },
    };
}

function startDuration(input, total) {
    const now = nowSeconds(input);
    const seconds = Math.max(1, Math.min(total, 24 * 3600));
    return durationView({
        ...input,
        storage: withStorage(input, {
            d_end: now + seconds,
            d_left: null,
            d_done: null,
            d_total: seconds,
            tz_offset: offsetOf(input),
        }),
    }, now);
}

function durationAction(input, id, form) {
    const now = nowSeconds(input);
    const state = durationState(input, now);
    if (id === "start") {
        const hours = parsePart(form.hours, 23);
        const minutes = parsePart(form.minutes, 59);
        const seconds = parsePart(form.seconds, 59);
        const total = hours * 3600 + minutes * 60 + seconds;
        if (total <= 0) {
            const view = durationView(input, now);
            view.status.summary = "時分秒都是 0，先設一個長度";
            return view;
        }
        return startDuration(input, total);
    }
    if (id === "quick5") return startDuration(input, 5 * 60);
    if (id === "quick15") return startDuration(input, 15 * 60);
    if (id === "quick30") return startDuration(input, 30 * 60);
    if (id === "pause") {
        if (state.kind !== "running") return durationView(input, now);
        return durationView({
            ...input,
            storage: withStorage(input, {d_end: null, d_left: Math.max(state.end - now, 1)}),
        }, now);
    }
    if (id === "resume") {
        if (state.kind !== "paused") return durationView(input, now);
        return durationView({
            ...input,
            storage: withStorage(input, {d_end: now + state.left, d_left: null}),
        }, now);
    }
    if (id === "plus1") {
        if (state.kind === "running") {
            return durationView({
                ...input,
                storage: withStorage(input, {d_end: state.end + 60, d_total: (positive(input, "d_total") ?? 0) + 60}),
            }, now);
        }
        if (state.kind === "paused") {
            return durationView({
                ...input,
                storage: withStorage(input, {d_left: state.left + 60, d_total: (positive(input, "d_total") ?? 0) + 60}),
            }, now);
        }
        return durationView(input, now);
    }
    if (id === "again") {
        const total = positive(input, "d_total");
        if (total !== null) return startDuration(input, total);
        return durationView({...input, storage: withStorage(input, {d_done: null})}, now);
    }
    // cancel 與 dismiss 都回到設定時長；保留上一輪長度方便再按開始。
    return durationView({
        ...input,
        storage: withStorage(input, {d_end: null, d_left: null, d_done: null}),
    }, now);
}

// —— 倒數（指定日期）：往下數到某一天的某個時刻 ——
function storedTarget(input) {
    const value = Number(input.storage?.target_at);
    return Number.isFinite(value) && value > 0 ? Math.floor(value) : null;
}

// 島上按過「套用」之後以儲存的目標時間為準，沒動過就跟清單設定走。
function targetOf(input) {
    const saved = storedTarget(input);
    if (saved !== null) return saved;
    return wallClock(input.settings?.date, input.settings?.time, offsetOf(input));
}

function dateView(input, targetAt) {
    const title = clean(input.settings?.title, 20, "倒數");
    const done = clean(input.settings?.done, 12, "時間到");
    const offset = offsetOf(input);
    const seconds = nowSeconds(input);
    const running = targetAt !== null && targetAt > seconds;
    const format = input.settings?.format === "HH:mm:ss" ? "HH:mm:ss" : "d天 HH:mm";
    const shown = targetAt === null
        ? {date: String(input.settings?.date ?? ""), time: String(input.settings?.time ?? "")}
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
        status.countdown = [{label: title, target_at: targetAt, format, done_label: done}];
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
    if (downKind(input) === "date") return dateView(input, targetOf(input));
    return durationView(input, nowSeconds(input));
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
    if (downKind(input) === "duration") {
        return durationAction(input, id, input.action?.form ?? {});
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
    return dateView(input, next);
}

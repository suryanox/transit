import { useEffect, useState } from "react";
import {
    Button,
    Chip,
    Dialog,
    DialogActions,
    DialogContent,
    DialogTitle,
    IconButton,
    Stack,
    Switch,
    TextField,
    Tooltip,
    Typography,
} from "@mui/material";
import { Delete as DeleteIcon, Edit as EditIcon } from "@mui/icons-material";
import { invoke } from "@tauri-apps/api/core";
import { MockRule } from "../types";
import { formatHeaders, parseHeaders } from "../utils/headers";
import { blankMock } from "../utils/mocks";
import { Field } from "./Field";

interface FieldExtra {
    hint?: string;
    width?: number;
    grow?: boolean;
    placeholder?: string;
    multiline?: boolean;
    minRows?: number;
    maxRows?: number;
}

interface MocksDialogProps {
    endpointId: string;
    draft: MockRule | null;
    onClose: () => void;
}

interface Form {
    rule: MockRule;
    headers: string;
    status: string;
    delay: string;
}

const monospace = { sx: { fontFamily: '"JetBrains Mono", monospace', fontSize: "12px" } };

function toForm(rule: MockRule): Form {
    return {
        rule,
        headers: formatHeaders(rule.headers),
        status: String(rule.status),
        delay: String(rule.delay_ms),
    };
}

export function MocksDialog({ endpointId, draft, onClose }: MocksDialogProps) {
    const [rules, setRules] = useState<MockRule[] | null>(null);
    const [form, setForm] = useState<Form | null>(() => (draft ? toForm(draft) : null));
    const [error, setError] = useState("");

    useEffect(() => {
        invoke<MockRule[]>("get_mocks", { endpointId })
            .then(setRules)
            .catch((reason) => setError(String(reason)));
    }, [endpointId]);

    const persist = async (next: MockRule[]) => {
        setError("");
        try {
            await invoke("set_mocks", { endpointId, mocks: next });
            setRules(next);
            return true;
        } catch (reason) {
            setError(reason instanceof Error ? reason.message : String(reason));
            return false;
        }
    };

    const save = async () => {
        if (!form || !rules) return;
        const status = Number(form.status);
        const delay = Number(form.delay || 0);
        if (!Number.isInteger(status) || !Number.isInteger(delay) || delay < 0) {
            setError("Status and delay must be whole numbers.");
            return;
        }
        let headers: [string, string][];
        try {
            headers = parseHeaders(form.headers);
        } catch (reason) {
            setError(reason instanceof Error ? reason.message : String(reason));
            return;
        }
        const rule: MockRule = {
            ...form.rule,
            method: form.rule.method.trim().toUpperCase(),
            path: form.rule.path.trim(),
            status,
            delay_ms: delay,
            headers,
        };
        const exists = rules.some((item) => item.id === rule.id);
        const next = exists ? rules.map((item) => (item.id === rule.id ? rule : item)) : [...rules, rule];
        if (await persist(next)) setForm(null);
    };

    const edit = (name: "method" | "path" | "body", label: string, { hint, width, grow, ...input }: FieldExtra = {}) => (
        <Field label={label} hint={hint} width={width} grow={grow}>
            <TextField
                size="small"
                fullWidth
                value={form?.rule[name] ?? ""}
                onChange={(event) => form && setForm({ ...form, rule: { ...form.rule, [name]: event.target.value } })}
                slotProps={{ htmlInput: monospace }}
                {...input}
            />
        </Field>
    );

    const text = (name: "headers" | "status" | "delay", label: string, { hint, width, grow, ...input }: FieldExtra = {}) => (
        <Field label={label} hint={hint} width={width} grow={grow}>
            <TextField
                size="small"
                fullWidth
                value={form?.[name] ?? ""}
                onChange={(event) => form && setForm({ ...form, [name]: event.target.value })}
                slotProps={{ htmlInput: monospace }}
                {...input}
            />
        </Field>
    );

    return (
        <Dialog open onClose={onClose} fullWidth maxWidth="md">
            <DialogTitle>{form ? "Mock response" : "Mock responses"}</DialogTitle>
            <DialogContent>
                {form ? (
                    <Stack spacing={2} sx={{ pt: 1 }}>
                        <Stack direction="row" spacing={2}>
                            {edit("method", "Method", { placeholder: "Any", width: 160, grow: false })}
                            {edit("path", "Path", { hint: "* matches any text, for example /users/*. The query string is ignored." })}
                        </Stack>
                        <Stack direction="row" spacing={2}>
                            {text("status", "Status")}
                            {text("delay", "Delay (ms)")}
                        </Stack>
                        {text("headers", "Headers (one per line)", { multiline: true, minRows: 3, maxRows: 8 })}
                        {edit("body", "Body", { multiline: true, minRows: 6, maxRows: 14 })}
                    </Stack>
                ) : rules === null ? (
                    <Typography color="text.secondary">Loading…</Typography>
                ) : rules.length === 0 ? (
                    <Typography color="text.secondary" sx={{ py: 2 }}>
                        No mocks yet. A request that matches a mock gets its response and never reaches the server.
                        You can also mock a captured request from its details.
                    </Typography>
                ) : (
                    <Stack spacing={0.5} sx={{ pt: 1 }}>
                        {rules.map((rule) => (
                            <Stack key={rule.id} direction="row" alignItems="center" spacing={1}>
                                <Switch
                                    size="small"
                                    checked={rule.enabled}
                                    onChange={(event) =>
                                        persist(rules.map((item) => (item.id === rule.id ? { ...item, enabled: event.target.checked } : item)))
                                    }
                                />
                                <Typography noWrap sx={{ flex: 1, minWidth: 0, ...monospace.sx, opacity: rule.enabled ? 1 : 0.5 }}>
                                    {rule.method || "ANY"} {rule.path}
                                </Typography>
                                {rule.delay_ms > 0 && <Chip size="small" label={`${rule.delay_ms} ms`} />}
                                <Chip size="small" label={rule.status} />
                                <Tooltip title="Edit">
                                    <IconButton size="small" onClick={() => setForm(toForm(rule))}>
                                        <EditIcon fontSize="small" />
                                    </IconButton>
                                </Tooltip>
                                <Tooltip title="Delete">
                                    <IconButton size="small" onClick={() => persist(rules.filter((item) => item.id !== rule.id))}>
                                        <DeleteIcon fontSize="small" />
                                    </IconButton>
                                </Tooltip>
                            </Stack>
                        ))}
                        <Typography variant="caption" color="text.secondary" sx={{ pt: 1 }}>
                            The first enabled mock that matches is used.
                        </Typography>
                    </Stack>
                )}
                {error && (
                    <Typography variant="caption" color="error" sx={{ display: "block", pt: 1 }}>
                        {error}
                    </Typography>
                )}
            </DialogContent>
            <DialogActions>
                {form ? (
                    <>
                        <Button onClick={() => (draft ? onClose() : setForm(null))}>Cancel</Button>
                        <Button variant="contained" disabled={rules === null} onClick={save}>
                            Save
                        </Button>
                    </>
                ) : (
                    <>
                        <Button onClick={() => setForm(toForm(blankMock()))} disabled={rules === null}>
                            Add mock
                        </Button>
                        <Button variant="contained" onClick={onClose}>
                            Done
                        </Button>
                    </>
                )}
            </DialogActions>
        </Dialog>
    );
}

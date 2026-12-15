import { useEffect, useState } from "react";
import {
    Button,
    Chip,
    Dialog,
    DialogActions,
    DialogContent,
    DialogTitle,
    IconButton,
    MenuItem,
    Stack,
    Switch,
    TextField,
    Tooltip,
    Typography,
} from "@mui/material";
import { Delete as DeleteIcon, Edit as EditIcon } from "@mui/icons-material";
import { invoke } from "@tauri-apps/api/core";
import { FailureKind, FailureRule } from "../types";
import { Field } from "./Field";

interface FieldExtra {
    hint?: string;
    width?: number;
    grow?: boolean;
    placeholder?: string;
}

interface FailuresDialogProps {
    endpointId: string;
    onClose: () => void;
}

interface Form {
    rule: FailureRule;
    latency: string;
    status: string;
    probability: string;
}

const monospace = { sx: { fontFamily: '"JetBrains Mono", monospace', fontSize: "12px" } };

const KINDS: Record<FailureKind, string> = {
    latency: "Add latency, then forward",
    error: "Return an error",
    drop: "Drop the connection",
};

function blankFailure(): FailureRule {
    return {
        id: crypto.randomUUID(),
        enabled: true,
        method: "",
        path: "/*",
        kind: "latency",
        latency_ms: 2000,
        status: 503,
        probability: 100,
    };
}

function toForm(rule: FailureRule): Form {
    return {
        rule,
        latency: String(rule.latency_ms),
        status: String(rule.status),
        probability: String(rule.probability),
    };
}

function describe(rule: FailureRule): string {
    const effect =
        rule.kind === "latency" ? `+${rule.latency_ms} ms` : rule.kind === "error" ? `${rule.status} error` : "drop connection";
    return rule.probability < 100 ? `${effect}, ${rule.probability}% of requests` : effect;
}

export function FailuresDialog({ endpointId, onClose }: FailuresDialogProps) {
    const [rules, setRules] = useState<FailureRule[] | null>(null);
    const [form, setForm] = useState<Form | null>(null);
    const [error, setError] = useState("");

    useEffect(() => {
        invoke<FailureRule[]>("get_failures", { endpointId })
            .then(setRules)
            .catch((reason) => setError(String(reason)));
    }, [endpointId]);

    const persist = async (next: FailureRule[]) => {
        setError("");
        try {
            await invoke("set_failures", { endpointId, failures: next });
            setRules(next);
            return true;
        } catch (reason) {
            setError(reason instanceof Error ? reason.message : String(reason));
            return false;
        }
    };

    const save = async () => {
        if (!form || !rules) return;
        const latency = Number(form.latency);
        const status = Number(form.status);
        const probability = Number(form.probability);
        if (![latency, status, probability].every(Number.isInteger)) {
            setError("Delay, status and chance must be whole numbers.");
            return;
        }
        const rule: FailureRule = {
            ...form.rule,
            method: form.rule.method.trim().toUpperCase(),
            path: form.rule.path.trim(),
            latency_ms: latency,
            status,
            probability,
        };
        const exists = rules.some((item) => item.id === rule.id);
        const next = exists ? rules.map((item) => (item.id === rule.id ? rule : item)) : [...rules, rule];
        if (await persist(next)) setForm(null);
    };

    const rule = form?.rule;
    const field = (label: string, value: string, onChange: (value: string) => void, { hint, width, grow, ...input }: FieldExtra = {}) => (
        <Field label={label} hint={hint} width={width} grow={grow}>
            <TextField
                size="small"
                fullWidth
                value={value}
                onChange={(event) => onChange(event.target.value)}
                slotProps={{ htmlInput: monospace }}
                {...input}
            />
        </Field>
    );

    return (
        <Dialog open onClose={onClose} fullWidth maxWidth="sm">
            <DialogTitle>{form ? "Simulate a failure" : "Simulated failures"}</DialogTitle>
            <DialogContent>
                {form && rule ? (
                    <Stack spacing={2} sx={{ pt: 1 }}>
                        <Stack direction="row" spacing={2}>
                            {field("Method", rule.method, (value) => setForm({ ...form, rule: { ...rule, method: value } }), {
                                placeholder: "Any",
                                width: 160,
                                grow: false,
                            })}
                            {field("Path", rule.path, (value) => setForm({ ...form, rule: { ...rule, path: value } }), {
                                hint: "* matches any text. The query string is ignored.",
                            })}
                        </Stack>
                        <Field label="What happens">
                        <TextField
                            select
                            size="small"
                            fullWidth
                            value={rule.kind}
                            onChange={(event) => setForm({ ...form, rule: { ...rule, kind: event.target.value as FailureKind } })}
                        >
                            {Object.entries(KINDS).map(([kind, label]) => (
                                <MenuItem key={kind} value={kind}>
                                    {label}
                                </MenuItem>
                            ))}
                        </TextField>
                        </Field>
                        <Stack direction="row" spacing={2}>
                            {rule.kind === "latency" && field("Delay (ms)", form.latency, (value) => setForm({ ...form, latency: value }))}
                            {rule.kind === "error" && field("Status", form.status, (value) => setForm({ ...form, status: value }))}
                            {field("Chance (%)", form.probability, (value) => setForm({ ...form, probability: value }), {
                                hint: "Share of matching requests affected.",
                            })}
                        </Stack>
                    </Stack>
                ) : rules === null ? (
                    <Typography color="text.secondary">Loading…</Typography>
                ) : rules.length === 0 ? (
                    <Typography color="text.secondary" sx={{ py: 2 }}>
                        No failures yet. Add one to see how your app copes with slow responses, server errors or a connection that
                        drops. Real traffic is changed only while a rule is switched on.
                    </Typography>
                ) : (
                    <Stack spacing={0.5} sx={{ pt: 1 }}>
                        {rules.map((item) => (
                            <Stack key={item.id} direction="row" alignItems="center" spacing={1}>
                                <Switch
                                    size="small"
                                    checked={item.enabled}
                                    onChange={(event) =>
                                        persist(rules.map((other) => (other.id === item.id ? { ...other, enabled: event.target.checked } : other)))
                                    }
                                />
                                <Typography noWrap sx={{ flex: 1, minWidth: 0, ...monospace.sx, opacity: item.enabled ? 1 : 0.5 }}>
                                    {item.method || "ANY"} {item.path}
                                </Typography>
                                <Chip size="small" label={describe(item)} />
                                <Tooltip title="Edit">
                                    <IconButton size="small" onClick={() => setForm(toForm(item))}>
                                        <EditIcon fontSize="small" />
                                    </IconButton>
                                </Tooltip>
                                <Tooltip title="Delete">
                                    <IconButton size="small" onClick={() => persist(rules.filter((other) => other.id !== item.id))}>
                                        <DeleteIcon fontSize="small" />
                                    </IconButton>
                                </Tooltip>
                            </Stack>
                        ))}
                        <Typography variant="caption" color="text.secondary" sx={{ pt: 1 }}>
                            For each request, rules are tried in order and the first one that applies is used. Failures come before
                            mocks.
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
                        <Button onClick={() => setForm(null)}>Cancel</Button>
                        <Button variant="contained" disabled={rules === null} onClick={save}>
                            Save
                        </Button>
                    </>
                ) : (
                    <>
                        <Button onClick={() => setForm(toForm(blankFailure()))} disabled={rules === null}>
                            Add failure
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

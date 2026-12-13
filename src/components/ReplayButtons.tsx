import { useState } from "react";
import { Button, Dialog, DialogActions, DialogContent, DialogTitle, Stack, TextField, Typography } from "@mui/material";
import { Edit as EditIcon, Replay as ReplayIcon } from "@mui/icons-material";
import { invoke } from "@tauri-apps/api/core";
import { RequestLog } from "../types";

const MANAGED_HEADERS = ["host", "content-length", "connection", "transfer-encoding", "upgrade"];
const monospace = { sx: { fontFamily: '"JetBrains Mono", monospace', fontSize: "12px" } };

function toDraft(log: RequestLog) {
    return {
        method: log.method,
        path: log.path,
        headers: Object.entries(log.request_headers)
            .filter(([name]) => !MANAGED_HEADERS.includes(name.toLowerCase()))
            .flatMap(([name, value]) => [value].flat().map((item) => `${name}: ${item}`))
            .join("\n"),
        body: log.request_body ?? "",
    };
}

function parseHeaders(text: string): [string, string][] {
    return text
        .split("\n")
        .filter((line) => line.trim())
        .map((line) => {
            const colon = line.indexOf(":");
            if (colon < 1) throw new Error(`Write each header as "Name: value". Check: ${line}`);
            return [line.slice(0, colon).trim(), line.slice(colon + 1).trim()];
        });
}

export function ReplayButtons({ log }: { log: RequestLog }) {
    const [draft, setDraft] = useState(() => toDraft(log));
    const [editing, setEditing] = useState(false);
    const [sending, setSending] = useState(false);
    const [error, setError] = useState("");
    const binary = log.request_body_base64 === true;

    const send = async (values: ReturnType<typeof toDraft>) => {
        setSending(true);
        setError("");
        try {
            await invoke("replay_request", {
                endpointId: log.endpoint_id,
                request: {
                    method: values.method,
                    path: values.path,
                    headers: parseHeaders(values.headers),
                    body: values.body || null,
                    body_is_base64: binary,
                },
            });
            setEditing(false);
        } catch (reason) {
            setError(reason instanceof Error ? reason.message : String(reason));
        } finally {
            setSending(false);
        }
    };

    const field = (name: keyof ReturnType<typeof toDraft>, label: string, rows?: number) => (
        <TextField
            label={label}
            size="small"
            fullWidth
            multiline={rows !== undefined}
            minRows={rows}
            maxRows={12}
            value={draft[name]}
            disabled={name === "body" && binary}
            onChange={(event) => setDraft({ ...draft, [name]: event.target.value })}
            slotProps={{ htmlInput: monospace }}
        />
    );

    if (log.response_status === 101) return null;

    return (
        <>
            {error && !editing && (
                <Typography variant="caption" color="error" sx={{ mr: "auto" }}>
                    {error}
                </Typography>
            )}
            <Button size="small" variant="outlined" startIcon={<ReplayIcon />} disabled={sending} onClick={() => send(toDraft(log))}>
                Replay
            </Button>
            <Button
                size="small"
                variant="outlined"
                startIcon={<EditIcon />}
                onClick={() => {
                    setDraft(toDraft(log));
                    setError("");
                    setEditing(true);
                }}
            >
                Edit & resend
            </Button>
            <Dialog open={editing} onClose={() => setEditing(false)} fullWidth maxWidth="md">
                <DialogTitle>Edit & resend</DialogTitle>
                <DialogContent>
                    <Stack spacing={2} sx={{ pt: 1 }}>
                        {field("method", "Method")}
                        {field("path", "Path and query")}
                        {field("headers", "Headers (one per line)", 5)}
                        {field("body", binary ? "Binary body as base64 (sent unchanged)" : "Body", 6)}
                        {error && (
                            <Typography variant="caption" color="error">
                                {error}
                            </Typography>
                        )}
                    </Stack>
                </DialogContent>
                <DialogActions>
                    <Button onClick={() => setEditing(false)}>Cancel</Button>
                    <Button variant="contained" disabled={sending} onClick={() => send(draft)}>
                        Send
                    </Button>
                </DialogActions>
            </Dialog>
        </>
    );
}

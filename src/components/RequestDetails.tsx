import { ReactNode, useState } from "react";
import { Box, Typography, Stack, Button, Tabs, Tab } from "@mui/material";
import { Terminal as TerminalIcon, Science as MockIcon } from "@mui/icons-material";
import { RequestLog } from "../types";
import {
    SLOW_COLOR,
    formatDuration,
    formatJson,
    getStatusColor,
    headerPairs,
    methodStyle,
    statusText,
} from "../utils";
import { CodeBlock } from "./CodeBlock";
import { CopyButton } from "./CopyButton";
import { ReplayButtons } from "./ReplayButtons";

interface RequestDetailsProps {
    log: RequestLog;
    localPort: number;
    onMock: (log: RequestLog) => void;
}

const MONO = '"JetBrains Mono", "SF Mono", monospace';

function shellQuote(value: string): string {
    return `'${value.replace(/'/g, "'\\''")}'`;
}

function Section({ title, count, copy, children }: { title: string; count?: number; copy: string; children: ReactNode }) {
    return (
        <Box>
            <Box sx={{ display: "flex", alignItems: "center", justifyContent: "space-between", mb: 1, minHeight: 28 }}>
                <Typography sx={{ fontSize: 13, fontWeight: 600 }}>
                    {title}
                    {count !== undefined && (
                        <Box component="span" sx={{ ml: 1, fontFamily: MONO, fontSize: 11, fontWeight: 400, color: "text.disabled" }}>
                            {count}
                        </Box>
                    )}
                </Typography>
                <CopyButton text={copy} />
            </Box>
            {children}
        </Box>
    );
}

function PairTable({ pairs }: { pairs: [string, string][] }) {
    return (
        <Box sx={{ border: 1, borderColor: "divider", borderRadius: 2, overflow: "hidden", bgcolor: "background.default" }}>
            {pairs.map(([name, value], index) => (
                <Box
                    key={index}
                    sx={{
                        display: "grid",
                        gridTemplateColumns: "minmax(110px, 36%) minmax(0, 1fr)",
                        columnGap: 2,
                        px: 1.5,
                        py: 0.6,
                        fontFamily: MONO,
                        fontSize: 12,
                        lineHeight: 1.5,
                        borderTop: index ? 1 : 0,
                        borderColor: "divider",
                    }}
                >
                    <Box sx={{ color: "text.secondary", wordBreak: "break-all" }}>
                        {index > 0 && pairs[index - 1][0] === name ? "" : name}
                    </Box>
                    <Box sx={{ wordBreak: "break-all" }}>{value}</Box>
                </Box>
            ))}
        </Box>
    );
}

function Quiet({ children }: { children: ReactNode }) {
    return <Typography sx={{ fontSize: 12, color: "text.disabled" }}>{children}</Typography>;
}

const pairsToText = (pairs: [string, string][]) => pairs.map(([name, value]) => `${name}: ${value}`).join("\n");

export function RequestDetails({ log, localPort, onMock }: RequestDetailsProps) {
    const [tab, setTab] = useState<"response" | "request">("response");

    const curl = [
        `curl ${shellQuote(`http://localhost:${localPort}${log.path}`)}`,
        `-X ${log.method}`,
        ...Object.entries(log.request_headers)
            .filter(([key]) => !["host", "content-length", "connection"].includes(key.toLowerCase()))
            .flatMap(([key, value]) => [value].flat().map((item) => `-H ${shellQuote(`${key}: ${item}`)}`)),
        ...(log.request_body ? [`--data-raw ${shellQuote(log.request_body)}`] : []),
    ].join(" \\\n  ");

    const requestHeaders = headerPairs(log.request_headers);
    const responseHeaders = headerPairs(log.response_headers);
    const query = Object.entries(log.query_params);
    const requestBody = formatJson(log.request_body);
    const responseBody = formatJson(log.response_body);
    const location = log.response_headers.location;
    const slow = !log.in_progress && log.duration_ms >= 1000;
    const status =
        log.response_status === 0 ? "No response" : `${log.response_status} ${statusText(log.response_status)}`.trim();

    return (
        <Box sx={{ flex: 1, display: "flex", flexDirection: "column", minWidth: 0, overflow: "hidden" }}>
            <Box sx={{ px: 2.5, pt: 2, pb: 1.5, bgcolor: "background.paper" }}>
                <Box sx={{ display: "flex", alignItems: "baseline", justifyContent: "space-between", gap: 2 }}>
                    <Box sx={{ display: "flex", alignItems: "baseline", gap: 1.25, minWidth: 0 }}>
                        <Box component="span" sx={{ fontFamily: MONO, fontSize: 12, flexShrink: 0, ...methodStyle(log.method) }}>
                            {log.method}
                        </Box>
                        <Typography sx={{ fontFamily: MONO, fontSize: 14, fontWeight: 500, wordBreak: "break-all" }}>
                            {log.path}
                        </Typography>
                    </Box>
                    <Typography sx={{ fontFamily: MONO, fontSize: 11, color: "text.disabled", flexShrink: 0 }}>
                        {new Date(log.timestamp).toLocaleTimeString()}
                    </Typography>
                </Box>
                <Box sx={{ mt: 0.75, display: "flex", alignItems: "baseline", gap: 2, fontFamily: MONO, fontSize: 12 }}>
                    <Box component="span" sx={{ fontWeight: 600, color: getStatusColor(log.response_status) }}>
                        {status}
                    </Box>
                    <Box component="span" sx={{ color: slow ? SLOW_COLOR : "text.secondary" }}>
                        {log.in_progress ? "live" : formatDuration(log.duration_ms)}
                    </Box>
                </Box>
                {(log.mocked || log.simulated || location) && (
                    <Stack spacing={0.25} sx={{ mt: 1 }}>
                        {log.mocked && (
                            <Typography sx={{ fontSize: 12, color: "info.main" }}>This response was mocked.</Typography>
                        )}
                        {log.simulated && (
                            <Typography sx={{ fontSize: 12, color: SLOW_COLOR }}>Simulated: {log.simulated}</Typography>
                        )}
                        {location && log.response_status >= 300 && log.response_status < 400 && (
                            <Typography sx={{ fontSize: 12, color: "text.secondary", wordBreak: "break-all" }}>
                                Redirects to {log.redirect_to ?? String(location)}
                            </Typography>
                        )}
                    </Stack>
                )}
            </Box>
            <Box
                sx={{
                    px: 2.5,
                    pb: 1.5,
                    display: "flex",
                    alignItems: "center",
                    flexWrap: "wrap",
                    gap: 0.75,
                    bgcolor: "background.paper",
                    "& .MuiButton-root": {
                        color: "text.secondary",
                        borderColor: "divider",
                        "&:hover": { color: "text.primary", borderColor: "text.secondary", bgcolor: "transparent" },
                    },
                }}
            >
                <ReplayButtons key={log.id} log={log} />
                {log.response_status !== 101 && (
                    <Button size="small" variant="outlined" startIcon={<MockIcon />} onClick={() => onMock(log)}>
                        Mock response
                    </Button>
                )}
                <Button size="small" variant="outlined" startIcon={<TerminalIcon />} onClick={() => navigator.clipboard.writeText(curl)}>
                    Copy as cURL
                </Button>
            </Box>
            <Tabs
                value={tab}
                onChange={(_, value) => setTab(value)}
                sx={{
                    px: 2.5,
                    minHeight: 38,
                    borderTop: 1,
                    borderBottom: 1,
                    borderColor: "divider",
                    bgcolor: "background.paper",
                    "& .MuiTabs-indicator": { height: 2, bgcolor: "text.primary" },
                    "& .MuiTab-root": {
                        minHeight: 38,
                        minWidth: 0,
                        px: 0,
                        mr: 3,
                        textTransform: "none",
                        fontSize: 13,
                        fontWeight: 500,
                        color: "text.secondary",
                        "&.Mui-selected": { color: "text.primary" },
                    },
                }}
            >
                <Tab value="response" label="Response" disableRipple />
                <Tab value="request" label="Request" disableRipple />
            </Tabs>
            <Box sx={{ flex: 1, overflow: "auto", p: 2.5 }}>
                {tab === "response" ? (
                    <Stack spacing={3}>
                        <Section title="Headers" count={responseHeaders.length} copy={pairsToText(responseHeaders)}>
                            {responseHeaders.length > 0 ? <PairTable pairs={responseHeaders} /> : <Quiet>No headers.</Quiet>}
                        </Section>
                        <Section title="Body" copy={responseBody ?? ""}>
                            {log.response_truncated && (
                                <Typography sx={{ mb: 1, fontSize: 12, color: SLOW_COLOR }}>
                                    The logged body is incomplete. The log keeps up to 2 MB.
                                </Typography>
                            )}
                            {responseBody ? (
                                <CodeBlock content={responseBody} language="json" />
                            ) : (
                                <Quiet>{log.in_progress ? "Waiting for the response body…" : "This response has no body."}</Quiet>
                            )}
                        </Section>
                    </Stack>
                ) : (
                    <Stack spacing={3}>
                        {query.length > 0 && (
                            <Section title="Query" count={query.length} copy={pairsToText(query)}>
                                <PairTable pairs={query} />
                            </Section>
                        )}
                        <Section title="Headers" count={requestHeaders.length} copy={pairsToText(requestHeaders)}>
                            {requestHeaders.length > 0 ? <PairTable pairs={requestHeaders} /> : <Quiet>No headers.</Quiet>}
                        </Section>
                        <Section title="Body" copy={requestBody ?? ""}>
                            {requestBody ? <CodeBlock content={requestBody} language="json" /> : <Quiet>This request has no body.</Quiet>}
                        </Section>
                    </Stack>
                )}
            </Box>
        </Box>
    );
}

import { MockRule, RequestLog } from "../types";

const NOT_COPIED = ["content-length", "content-encoding", "transfer-encoding", "connection"];

export function blankMock(): MockRule {
    return {
        id: crypto.randomUUID(),
        enabled: true,
        method: "",
        path: "/",
        status: 200,
        headers: [["Content-Type", "application/json"]],
        body: "{}",
        delay_ms: 0,
    };
}

/** A mock that answers with the response captured in `log`. */
export function mockFromLog(log: RequestLog): MockRule {
    const contentType = String(log.response_headers["content-type"] ?? "");
    const isText = /json|text|xml|javascript|html|x-www-form-urlencoded/i.test(contentType);

    return {
        id: crypto.randomUUID(),
        enabled: true,
        method: log.method,
        path: log.path.split("?")[0],
        status: log.response_status,
        headers: Object.entries(log.response_headers)
            .filter(([name]) => !NOT_COPIED.includes(name.toLowerCase()))
            .flatMap(([name, value]) => [value].flat().map((item): [string, string] => [name, item])),
        body: isText && !log.response_truncated ? (log.response_body ?? "") : "",
        delay_ms: 0,
    };
}

import React from "react";
import {AbsoluteFill, Composition, interpolate, useCurrentFrame} from "remotion";
import evidence from "../../data.json";

const ink = "#eff8fc";
const muted = "#a7bdc9";
const teal = "#60e6bc";
const amber = "#ffd18a";

type Line = {text: string; color?: string};

const Terminal: React.FC<{title: string; path: string; lines: Line[]; color: string}> =
({title, path, lines, color}) => <div style={{width: 555, minHeight: 340, background: "#101e2c",
  border: "2px solid #2b4152", borderRadius: 18, overflow: "hidden", boxShadow: "0 22px 50px #0006"}}>
  <div style={{padding: "18px 22px", borderBottom: "1px solid #2b4152", display: "flex", gap: 16}}>
    <span style={{color: "#f58184"}}>● <span style={{color: "#f2c068"}}>●</span> <span style={{color: teal}}>●</span></span>
    <b style={{fontSize: 19, color}}>{title}</b>
  </div>
  <div style={{padding: "14px 23px 0", fontSize: 17, color: muted}}>{path}</div>
  <div style={{padding: "23px 24px", fontFamily: "Menlo, monospace", fontSize: 20, lineHeight: 1.85}}>
    {lines.map((line, index) => <div key={index} style={{color: line.color ?? ink}}>{line.text}</div>)}
  </div>
</div>;

const Compare: React.FC<{title: string; subtitle: string; label: string; before: Line[]; after: Line[]}> =
({title, subtitle, label, before, after}) => <AbsoluteFill style={{padding: "50px 60px", color: ink}}>
  <div style={{fontSize: 17, fontWeight: 800, letterSpacing: 4, color: teal}}>SQRING / BEFORE → AFTER</div>
  <div style={{fontSize: 42, fontWeight: 850, marginTop: 18}}>{title}</div>
  <div style={{fontSize: 21, color: muted, marginTop: 8}}>{subtitle}</div>
  <div style={{display: "flex", justifyContent: "space-between", marginTop: 43}}>
    <Terminal title="BEFORE · direct MCP" path="Agent → upstream server" lines={before} color={amber}/>
    <Terminal title="AFTER · SQRing" path="Agent → gateway → same upstream" lines={after} color={teal}/>
  </div>
  <div style={{position: "absolute", left: 60, right: 60, bottom: 30, color: muted, fontSize: 16,
    display: "flex", justifyContent: "space-between"}}><span>{label}</span><span>Illustrative layout · recorded outcomes</span></div>
</AbsoluteFill>;

const Title: React.FC = () => <AbsoluteFill style={{display: "flex", flexDirection: "column",
  alignItems: "center", justifyContent: "center", color: ink, textAlign: "center"}}>
  <div style={{fontSize: 23, fontWeight: 800, letterSpacing: 5, color: teal}}>SQRING</div>
  <div style={{fontSize: 66, lineHeight: 1.1, fontWeight: 900, marginTop: 22}}>One agent task.<br/>Two MCP paths.</div>
  <div style={{fontSize: 26, color: muted, marginTop: 25}}>Direct to the server · Through the gateway</div>
  <div style={{fontSize: 18, color: amber, marginTop: 70}}>Evidence-labelled preview · not a performance claim</div>
</AbsoluteFill>;

const End: React.FC = () => <AbsoluteFill style={{display: "flex", flexDirection: "column",
  justifyContent: "center", padding: 85, color: ink}}>
  <div style={{fontSize: 21, letterSpacing: 4, color: teal}}>WHAT THE DEMO SHOWS</div>
  <div style={{fontSize: 52, lineHeight: 1.2, fontWeight: 850, marginTop: 26}}>
    Persistent memory.<br/>Opt-in caching.<br/>Changed-tool quarantine.</div>
  <div style={{fontSize: 21, color: muted, marginTop: 35, maxWidth: 1050, lineHeight: 1.4}}>
    S1 is scripted MCP behavior; S3/S4 are provisional local Codex captures pending privacy review.
    T9 and Linux gateway-overhead results are not measured.</div>
  <div style={{fontSize: 18, color: amber, marginTop: 32}}>No io_uring-versus-epoll speed claim.</div>
</AbsoluteFill>;

const segment = (frame: number, start: number, end: number) => interpolate(
  frame, [start, start + 16, end - 16, end], [0, 1, 1, 0],
  {extrapolateLeft: "clamp", extrapolateRight: "clamp"});

const DURATION = 1380;

export const MyComponent: React.FC = () => {
  const frame = useCurrentFrame();
  const s1 = evidence.memory_demo;
  const s3 = evidence.live_demo.s3;
  const audit = evidence.live_demo.s3_audit;
  const directCalls = s3.flatMap((trial) => trial.direct.completed_tools).length;
  const upstreamCalls = audit.filter((entry) => entry.source === "upstream").length;
  const cacheHits = audit.filter((entry) => entry.status === "cache_hit").length;
  const s4 = evidence.live_demo.s4;
  const directMutable = s4.every((trial) => trial.direct.completed_tools.includes("mutable"));
  const gatewayMutable = s4.some((trial) => trial.gateway.completed_tools.includes("mutable"));
  const gatewayStable = s4.every((trial) => trial.gateway.completed_tools.includes("stable"));
  return <AbsoluteFill style={{background: "radial-gradient(circle at 60% 0%, #173a4c, #07111d 62%)",
    fontFamily: "Inter, -apple-system, sans-serif"}}>
    <AbsoluteFill style={{opacity: interpolate(frame, [0, 130, 150], [1, 1, 0],
      {extrapolateLeft: "clamp", extrapolateRight: "clamp"})}}><Title/></AbsoluteFill>
    <AbsoluteFill style={{opacity: segment(frame, 145, 340)}}><Compare
      title="Can the agent remember after restart?" subtitle="Same upstream fixture · separate sessions"
      before={[{text: "$ tools/list"}, {text: s1.before.memory_tool_available ? "memory tool available" : "memory tool unavailable", color: amber},
        {text: "$ restart; recall fact"}, {text: "No native shared memory", color: amber}]}
      after={[{text: "$ memory_record(fact)"}, {text: "$ restart client session"},
        {text: "$ memory_recall(fact)"}, {text: s1.after.recalled_after_restart ? "Fact recovered" : "Recall unconfirmed", color: teal}]}
      label="S1 · scripted MCP client, not live Codex · tokens not measured"/></AbsoluteFill>
    <AbsoluteFill style={{opacity: segment(frame, 335, 700)}}><Compare
      title="Does a repeated call reach upstream?" subtitle="Same Everything tool · cache enabled only in AFTER"
      before={[{text: "$ call tool twice per session"}, {text: `${directCalls} completed tool calls`, color: teal},
        {text: "No gateway cache"}]}
      after={[{text: "$ call tool twice per session"}, {text: `${upstreamCalls} upstream call`, color: teal},
        {text: `${cacheHits} cache hits`, color: teal}, {text: "Cache warm across sessions", color: amber}]}
      label="S3 · local Codex 0.147.0 · three sessions per arm · no speed claim"/></AbsoluteFill>
    <AbsoluteFill style={{opacity: segment(frame, 695, 1060)}}><Compare
      title="What if an upstream tool changes?" subtitle="Description or annotations change between discovery calls"
      before={[{text: "$ tools/list: mutable + stable"},
        {text: directMutable ? "mutable still callable" : "mutable unconfirmed", color: amber},
        {text: "Direct path has no gateway check"}]}
      after={[{text: "$ tools/list: compare"},
        {text: gatewayMutable ? "quarantine unconfirmed" : "changed tool quarantined", color: teal},
        {text: gatewayStable ? "stable tool still callable" : "stable tool unconfirmed", color: teal}]}
      label="S4 · local mock upstream · three sessions per arm · scoped control"/></AbsoluteFill>
    <AbsoluteFill style={{opacity: segment(frame, 1055, DURATION)}}><End/></AbsoluteFill>
  </AbsoluteFill>;
};

export const MyComposition: React.FC = () => <Composition id="MyComp" component={MyComponent}
  durationInFrames={DURATION} fps={30} width={1280} height={720}/>;

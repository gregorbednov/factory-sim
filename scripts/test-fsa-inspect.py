"""Compare CLI and MCP inspection, editing and publication of automation diagrams."""

import argparse
import base64
import hashlib
import json
import math
import re
import shutil
from pathlib import Path
import subprocess
import tempfile
from xml.etree import ElementTree
from zipfile import ZipFile
import zlib


def cli(binary, project, *args):
    return json.loads(
        subprocess.check_output([binary, "fsa", "inspect", project, *args], text=True)
    )


def mcp_reports(binary, project, requests, tool_name="fsa_inspect", *, expect_error=False,
                forbidden_tools=()):
    command = [binary, "mcp"]
    if project is not None:
        command.append(project)

    with subprocess.Popen(
        command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
    ) as server:
        next_id = 0

        def request(method, params, *, notification=False, error=False):
            nonlocal next_id
            message = {"jsonrpc": "2.0", "method": method, "params": params}
            if not notification:
                next_id += 1
                message["id"] = next_id
            server.stdin.write(json.dumps(message) + "\n")
            server.stdin.flush()
            if notification:
                return None
            response = json.loads(server.stdout.readline())
            assert response["id"] == next_id and ("error" in response) == error, response
            if error:
                return response["error"]
            return response["result"]

        request(
            "initialize",
            {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {"name": "fsa-inspection-test", "version": "1"},
            },
        )
        request("notifications/initialized", {}, notification=True)
        tools = request("tools/list", {})["tools"]
        names = {tool["name"] for tool in tools}
        assert tool_name in names
        assert names.isdisjoint(forbidden_tools), names.intersection(forbidden_tools)
        reports = []
        for arguments in requests:
            result = request(
                "tools/call", {"name": tool_name, "arguments": arguments}, error=expect_error
            )
            if not expect_error:
                assert not result.get("isError"), result
            reports.append(result if expect_error else result["structuredContent"])
        server.stdin.close()
        assert server.wait(timeout=10) == 0
        return reports


def compare_edits(binary, project):
    def device(identifier, position, symbol, attributes="", functions="", *, linked=True):
        return {
            "action": "put_device", "id": identifier,
            "device": {
                "circuit": "pressure" if linked else None,
                "position": position, "name": identifier, "symbol": symbol,
                "designation": {"quantity": "P", "attributes": attributes, "functions": functions},
            },
        }

    actions = [
        {"action": "put_circuit", "id": "pressure",
         "circuit": {"number": 10, "name": "Pressure", "function": "Control"}},
        device("sensor", "10А", "field_instrument", "E"),
        device("transmitter", "10Б", "field_instrument", "T"),
        device("controller", "10В", "digital_block", functions="C"),
        device("actuator", "10Г", "actuator_fail_closed"),
        device("gauge", "11", "field_instrument", "I", linked=False),
    ]
    actions[2]["device"]["outline"] = "rectangle"
    actions[4]["device"]["manual_override"] = True
    actions[5]["device"].update(symbol="panel_safety_device", outline="diamond_in_square")
    actions[5]["device"]["designation"].update(modifier="Z", limit="HH")
    for source, target in [
        ("sensor", "transmitter"), ("transmitter", "controller"), ("controller", "actuator")
    ]:
        actions.append({
            "action": "put_signal", "id": f"{source}-{target}",
            "signal": {"from": source, "to": target, "kind": "intrinsically_safe_electrical"},
        })
    source_archive = base64.b64encode(project.read_bytes()).decode("ascii")
    with tempfile.TemporaryDirectory(prefix="factory-test-fsa-") as tmp:
        work = Path(tmp)
        edits = work / "edits.json"
        edits.write_text(json.dumps(actions), encoding="utf-8")
        cli_project = work / "cli.factory"
        mcp_project = work / "mcp.factory"
        subprocess.run(
            [binary, "fsa", "edit", project, "--actions", edits, "--output", cli_project],
            check=True,
        )
        (output,) = mcp_reports(binary, None, [
            {"factory_base64": source_archive, "actions": actions}
        ], tool_name="fsa_edit")
        mcp_project.write_bytes(base64.b64decode(output["factory_base64"]))
        actual = cli(binary, cli_project)
        assert actual == cli(binary, mcp_project)
        assert set(actual["design"]["devices"]) == {
            "sensor", "transmitter", "controller", "actuator", "gauge"
        }
        assert len(actual["design"]["signals"]) == 3
        instruments = actual["design"]["devices"]
        assert instruments["transmitter"]["outline"] == "rectangle"
        assert instruments["actuator"]["manual_override"] is True
        assert instruments["gauge"]["outline"] == "diamond_in_square"
        assert instruments["gauge"]["designation"]["limit"] == "HH"
        pdf = work / "symbols.pdf"
        sheet = "variant/spds-expanded"
        subprocess.run(
            [binary, "fsa", "export", cli_project, "--draft", "--sheet", sheet, "--output", pdf],
            check=True,
        )
        (remote_pdf,) = mcp_reports(binary, mcp_project, [{"draft": True, "sheets": [sheet]}],
                                   tool_name="fsa_export")
        assert base64.b64decode(remote_pdf["pdf_base64"]) == pdf.read_bytes()
        compare_line_patterns(binary, cli_project, work, sheet)
        projections = {
            sheet["spds_view"]: sheet["composition"] for sheet in actual["sheets"]
        }
        simplified = projections["simplified"]
        assert {item["item"]["id"] for item in simplified["items"]} == {
            "pressure", "gauge", "actuator"
        }
        assert len(simplified["connections"]) == 1
        assert len(projections["expanded"]["items"]) == 5
        assert len(projections["expanded"]["connections"]) == 3
        with ZipFile(project) as prior, ZipFile(cli_project) as after:
            for name in prior.namelist():
                if name != "automation.json":
                    assert prior.read(name) == after.read(name), name
        before_invalid_edit = cli_project.read_bytes()
        edits.write_text(json.dumps([{"action": "delete_device", "id": "transmitter"}]))
        invalid = subprocess.run(
            [binary, "fsa", "edit", cli_project, "--actions", edits, "--output", cli_project],
            capture_output=True,
            text=True,
        )
        assert invalid.returncode != 0 and "invalid FSA signal endpoints" in invalid.stderr
        assert cli_project.read_bytes() == before_invalid_edit
        wrong_outline = device("invalid", "99", "digital_block")
        wrong_outline["device"]["outline"] = "rectangle"
        edits.write_text(json.dumps([wrong_outline]), encoding="utf-8")
        invalid = subprocess.run(
            [binary, "fsa", "edit", cli_project, "--actions", edits, "--output", cli_project],
            capture_output=True,
            text=True,
        )
        assert invalid.returncode != 0 and "invalid FSA device outline (invalid)" in invalid.stderr
        assert cli_project.read_bytes() == before_invalid_edit
        compare_sheet_edits(binary, cli_project, work)


def compare_line_patterns(binary, project, work, sheet):
    actions = work / "line-pattern.json"
    changed = work / "line-pattern.factory"
    pdf = work / "line-pattern.pdf"
    catalog = json.loads(subprocess.check_output([binary, "fsa", "catalog"], text=True))["signal_lines"]
    (remote_catalog,) = mcp_reports(binary, project, [{}], tool_name="fsa_catalog")
    assert catalog == remote_catalog["signal_lines"]
    assert catalog["wireless_marks"] == ["wave", "zigzag"] and catalog["default_wireless_mark"] == "wave"
    assert set(catalog["kinds"]) == {
        "process_impulse", "electrical", "intrinsically_safe_electrical",
        "system_network", "optical_fiber", "wireless", "pneumatic",
    }
    positioned = work / "line-pattern-layout.factory"
    actions.write_text(json.dumps([
        {"action": "position", "item": {"kind": "device", "id": "sensor"}, "center": [90, 100]},
        {"action": "position", "item": {"kind": "device", "id": "transmitter"}, "center": [400, 100]},
        {"action": "publication", "publication": {"format": "a1"}},
    ]), encoding="utf-8")
    subprocess.run([binary, "fsa", "edit-sheet", project, "--sheet", sheet,
                    "--actions", actions, "--output", positioned], check=True, stdout=subprocess.DEVNULL)
    project = positioned
    patterns = {}
    for kind, mark in [(kind, None) for kind in catalog["kinds"] if kind != "pneumatic"] + [
        ("wireless", "wave"), ("wireless", "zigzag"),
    ]:
        signal = {"from": "sensor", "to": "transmitter", "kind": kind}
        if mark is not None:
            signal["wireless_mark"] = mark
        edits = [{
            "action": "put_signal", "id": "sensor-transmitter",
            "signal": signal,
        }]
        actions.write_text(json.dumps(edits), encoding="utf-8")
        subprocess.run([binary, "fsa", "edit", project, "--actions", actions, "--output", changed],
                       check=True, stdout=subprocess.DEVNULL)
        subprocess.run([binary, "fsa", "export", changed, "--draft", "--sheet", sheet, "--output", pdf],
                       check=True, stdout=subprocess.DEVNULL)
        patterns[kind, mark] = pdf.read_bytes()
        if mark == "zigzag":
            (saved,) = mcp_reports(binary, None, [{"actions": edits,
                "factory_base64": base64.b64encode(project.read_bytes()).decode("ascii"),
            }], tool_name="fsa_edit")
            assert changed.read_bytes() == base64.b64decode(saved["factory_base64"])
            local = cli(binary, changed)
            (remote,) = mcp_reports(binary, changed, [{}])
            assert local == remote and local["design"]["signals"]["sensor-transmitter"] == signal
            (issued,) = mcp_reports(binary, changed, [{"sheets": [sheet], "draft": True}], tool_name="fsa_export")
            assert patterns[kind, mark] == base64.b64decode(issued["pdf_base64"])
            with ZipFile(project) as original, ZipFile(changed) as updated:
                assert original.read("scene.json") == updated.read("scene.json")
    assert patterns["wireless", None] == patterns["wireless", "wave"]
    assert len(set(patterns.values())) == 7, "the six line kinds and alternative zigzag must have distinct PDF geometry"
    assert_printed_signal_patterns(patterns)

    edits[0]["signal"]["kind"] = "electrical"
    actions.write_text(json.dumps(edits), encoding="utf-8")
    valid = changed.read_bytes()
    invalid = subprocess.run([binary, "fsa", "edit", changed, "--actions", actions, "--output", changed],
                             capture_output=True, text=True)
    assert invalid.returncode != 0 and "wireless mark requires a wireless signal" in invalid.stderr
    assert changed.read_bytes() == valid


def assert_printed_signal_patterns(patterns):
    """Measure the safety mark pitch and wireless zigzag size in the PDF paths."""
    number = rb"(-?\d+(?:\.\d+)?)"
    point = number + rb" " + number
    matrix = re.compile(rb"(?m)^" + number + rb" 0 0 \1 " + point + rb" cm$")

    def diagram(pdf):
        for match in re.finditer(rb"/Filter /FlateDecode\s*>>\s*stream\r?\n", pdf):
            page = zlib.decompress(pdf[match.end():])
            if page.startswith(b"1 0 0 -1 "):
                transform = matrix.search(page)
                assert transform is not None
                return page, float(transform[1]) * 25.4 / 72
        raise AssertionError("missing diagram in signal PDF")

    page, scale = diagram(patterns["intrinsically_safe_electrical", None])
    marks = {}
    for path in re.finditer(rb"(?m)^" + point + rb" m\n" + point + rb" l\n", page):
        x1, y1, x2, y2 = (float(value) * scale for value in path.groups())
        if math.isclose(x2 - x1, 0.5, abs_tol=0.01) and math.isclose(y1 - y2, 2.4, abs_tol=0.01):
            marks.setdefault(round((y1 + y2) / 2, 2), []).append((x1 + x2) / 2)
    row = sorted(max(marks.values(), key=len))
    assert len(row) >= 4 and all(math.isclose(b - a, 15, abs_tol=0.02) for a, b in zip(row, row[1:])), row

    page, scale = diagram(patterns["wireless", "zigzag"])
    for path in re.finditer(rb"(?m)^" + point + rb" m\n" + (point + rb" l\n") * 3 + rb"0 0 0 RG\n", page):
        coordinates = [float(value) * scale for value in path.groups()]
        x, y = coordinates[::2], coordinates[1::2]
        if math.isclose(x[-1] - x[0], 4.0, abs_tol=0.01) and math.isclose(max(y) - min(y), 2.0, abs_tol=0.01):
            break
    else:
        raise AssertionError("missing wireless zigzag measuring 4 × 2 mm")


def compare_safety_enclosures(binary, source, work):
    expanded = "variant/spds-expanded"
    enclosure = {"kind": "safety_enclosure", "name": "ШПАЗ-1", "form": "cabinet"}
    device = {
        "position": "71", "name": "Контроль давления ПАЗ", "symbol": "panel_safety_device",
        "designation": {"quantity": "P", "modifier": "Z", "functions": "A"},
        "placement": enclosure,
    }
    retained = {
        **device, "position": "72", "name": "Индикация уровня ПАЗ",
        "designation": {"quantity": "L", "modifier": "Z", "attributes": "I"},
    }
    actions_file = work / "safety-edit.json"
    before = work / "safety-enclosure-gui.factory"
    edited = work / "safety-enclosure-verified.factory"

    def put(identifier, instrument):
        return {"action": "put_device", "id": identifier, "device": instrument}

    def mcp_edit(project, actions):
        return mcp_reports(binary, None, [{
            "factory_base64": base64.b64encode(project.read_bytes()).decode("ascii"),
            "actions": actions,
        }], tool_name="fsa_edit")[0]

    def edit(project, output, actions):
        actions_file.write_text(json.dumps(actions, ensure_ascii=False), encoding="utf-8")
        subprocess.run([binary, "fsa", "edit", project, "--actions", actions_file, "--output", output], check=True)
        remote = mcp_edit(project, actions)
        assert output.read_bytes() == base64.b64decode(remote["factory_base64"])

    edit(source, before, [
        put("safety-pressure", device), put("safety-level", retained),
        {"action": "put_signal", "id": "safety-line", "signal": {
            "from": "safety-pressure", "to": "safety-level", "kind": "electrical",
        }},
    ])
    compact = {**device, "placement": {**enclosure, "omit_diamond": True}}
    edit(before, edited, [put("safety-pressure", compact)])
    report = cli(binary, edited)
    (remote,) = mcp_reports(binary, edited, [{}])
    assert report == remote
    for sheet in report["sheets"]:
        items = {item["item"]["id"]: item for item in sheet["composition"]["items"]}
        if sheet["id"] == expanded:
            expected_group = {"kind": "safety_enclosure", "name": ["ШПАЗ-1", "cabinet"]}
            assert items["safety-pressure"]["group"] == items["safety-level"]["group"] == expected_group
            assert items["safety-pressure"]["omit_safety_diamond"]
        else:
            assert "group" not in items["safety-pressure"]
            assert "omit_safety_diamond" not in items["safety-pressure"]
        assert "omit_safety_diamond" not in items["safety-level"]

    def export(project, name, sheet):
        pdf = work / (name + ".pdf")
        subprocess.run([binary, "fsa", "export", project, "--draft", "--sheet", sheet, "--output", pdf],
                       check=True, stdout=subprocess.DEVNULL)
        return pdf.read_bytes()

    expanded_pdf = export(edited, "safety-enclosure-verified", expanded)
    (remote_export,) = mcp_reports(binary, edited, [{"sheets": [expanded], "draft": True}],
                                  tool_name="fsa_export")
    assert expanded_pdf == base64.b64decode(remote_export["pdf_base64"])
    def diamonds(pdf):
        paths = set()
        for stream in re.finditer(rb"/Filter /FlateDecode\s*>>\s*stream\r?\n", pdf):
            page = zlib.decompress(pdf[stream.end():])
            if not page.startswith(b"1 0 0 -1 "):
                continue
            for path in re.finditer(rb"(?m)^-?[\d.]+ -?[\d.]+ m\n(?:-?[\d.]+ -?[\d.]+ l\n){3}h\n", page):
                coordinates = list(map(float, re.findall(rb"-?[\d.]+", path[0])))
                x, y = coordinates[::2], coordinates[1::2]
                if all(x[i] != x[i-1] and y[i] != y[i-1] for i in range(4)):
                    paths.add(tuple(coordinates))
        return paths

    with_diamond = diamonds(export(before, "safety-enclosure-with-diamond", expanded))
    without_diamond = diamonds(expanded_pdf)
    assert without_diamond < with_diamond and len(with_diamond - without_diamond) == 1
    simplified = export(edited, "safety-simplified-edited", "main")
    assert simplified == export(before, "safety-simplified-baseline", "main")
    assert len(diamonds(simplified)) == 2
    with ZipFile(source) as input_project, ZipFile(edited) as saved:
        assert input_project.read("scene.json") == saved.read("scene.json")

    original = edited.read_bytes()
    for invalid, message in [
        (put("safety-pressure", {
            **compact, "designation": {"quantity": "P", "modifier": "S", "functions": "A"},
        }), "requires a panel safety device with modifier Z"),
        (put("safety-pressure", {
            **compact, "symbol": "panel_instrument",
        }), "requires a panel safety device with modifier Z"),
        (put("regular", {
            "position": "73", "name": "Индикация",
            "symbol": "panel_instrument", "placement": {"kind": "cabinet", "name": "шпаз-1"},
        }), "conflicting FSA enclosure types"),
    ]:
        actions_file.write_text(json.dumps([invalid]), encoding="utf-8")
        failed = subprocess.run([binary, "fsa", "edit", edited, "--actions", actions_file, "--output", edited],
                                text=True, capture_output=True)
        assert failed.returncode != 0 and message in failed.stderr, failed.stderr
        assert edited.read_bytes() == original
        try:
            mcp_edit(edited, [invalid])
        except AssertionError as rejected:
            assert message in str(rejected), rejected
        else:
            raise AssertionError("MCP accepted an invalid safety enclosure")

    issue = work / "safety-enclosure-issue.factory"
    publication = {"action": "publication", "publication": {
        "format": "a2", "designation": "ПАЗ-ТЕСТ", "object": "Учебный стенд",
        "title": "Схема автоматизации", "organization": "Лаборатория", "stage": "Р",
    }}
    attest = [
        {"action": "manual_check", "rule": rule, "attestation": {
            "decision": "checked", "reviewer": "Test engineer",
        }} for rule in ["process_representation", "instrument_notation", "signal_presentation"]
    ]
    actions_file.write_text(json.dumps([publication, *attest], ensure_ascii=False), encoding="utf-8")
    subprocess.run([binary, "fsa", "edit-sheet", edited, "--sheet", expanded,
                    "--actions", actions_file, "--output", issue], check=True)
    pdf = work / "safety-enclosure-issued.pdf"
    published = subprocess.run([binary, "fsa", "export", issue, "--sheet", expanded, "--output", pdf],
                               check=True, capture_output=True, text=True)
    (remote_issue,) = mcp_reports(binary, issue, [{"sheets": [expanded]}], tool_name="fsa_export")
    assert remote_issue["report"] == json.loads(published.stdout)
    assert remote_issue["report"]["ready"] and not remote_issue["report"]["draft"]
    assert pdf.read_bytes() == base64.b64decode(remote_issue["pdf_base64"])

    structural = work / "safety-structural.factory"
    edit(edited, structural, [
        {"action": "put_circuit", "id": "protection", "circuit": {
            "number": 73, "name": "Система ПАЗ", "function": "Защита",
        }},
        put("safety-pressure", {**compact, "position": "73А", "circuit": "protection"}),
        put("safety-level", {**retained, "position": "73Б", "circuit": "protection"}),
    ])
    subprocess.run([binary, "fsa", "create-sheet", structural, "--id", "protection", "--name", "Система ПАЗ",
                    "--view", "structural", "--circuit", "protection", "--output", structural], check=True)
    structural_sheet = cli(binary, structural, "--sheet", "variant/protection")["sheets"][0]
    structural_items = {item["item"]["id"]: item for item in structural_sheet["composition"]["items"]}
    assert structural_items["safety-pressure"]["omit_safety_diamond"]
    assert structural_items["safety-level"]["group"] == structural_items["safety-pressure"]["group"]
    assert len(diamonds(export(structural, "safety-structural-draft", "variant/protection"))) == 1
    print("CLI and MCP matched dedicated safety enclosure placement, symbol selection and PDF")


def compare_binary_logic(binary, source, work):
    sheet = "variant/spds-expanded"
    ready = work / "binary-connected.factory"
    gui = work / "binary-gui.factory"
    rejected = work / "binary-draft.factory"
    actions_file = work / "binary-actions.json"
    pdf = work / "binary-issued.pdf"
    catalog = json.loads(subprocess.check_output([binary, "fsa", "catalog"], text=True))["binary_logic"]
    (remote_catalog,) = mcp_reports(binary, None, [{}], tool_name="fsa_catalog")
    assert catalog == remote_catalog["binary_logic"]
    assert len(catalog["functions"]) == 13 and len(catalog["comparisons"]) == 6

    def invoke(project, output, actions, sheet_id=None):
        command = "edit-sheet" if sheet_id else "edit"
        args = {"factory_base64": base64.b64encode(project.read_bytes()).decode("ascii"), "actions": actions}
        options = ["--sheet", sheet_id] if sheet_id else []
        if sheet_id:
            args["sheet"] = sheet_id
        actions_file.write_text(json.dumps(actions, ensure_ascii=False), encoding="utf-8")
        (remote,) = mcp_reports(binary, None, [args], tool_name="fsa_" + command.replace("-", "_"))
        subprocess.run([binary, "fsa", command, project, *options,
                        "--actions", actions_file, "--output", output], check=True)
        assert output.read_bytes() == base64.b64decode(remote["factory_base64"])

    def put(identifier, position, logic=None):
        device = {"name": identifier, "position": position, "symbol": "field_instrument"}
        if logic is not None:
            device.update(symbol="binary_logic", binary_logic=logic)
        return {"action": "put_device", "id": identifier, "device": device}

    def connect(identifier, from_device, to_device, input_number=None, output_kind=None):
        signal = {"from": from_device, "to": to_device, "kind": "electrical"}
        if isinstance(input_number, str):
            signal["to_terminal"] = {"kind": input_number}
        elif input_number is not None:
            signal["to_terminal"] = {"kind": "input", "number": input_number}
        if output_kind:
            signal["from_terminal"] = {"kind": output_kind}
        return {"action": "put_signal", "id": identifier, "signal": signal}

    def place(identifier, x, y):
        return {"action": "position", "item": {"kind": "device", "id": identifier}, "center": [x, y]}

    def review(project, strict=True, sheet_id=sheet):
        cmd = [binary, "fsa", "review", project, "--sheet", sheet_id, "--strict"]
        local = subprocess.run(cmd, text=True, capture_output=True)
        assert (local.returncode == 0) == strict, local.stdout
        data = json.loads(local.stdout)
        (remote,) = mcp_reports(binary, project, [{"sheet": sheet_id}], tool_name="fsa_review")
        assert data == remote
        return data

    majority = {"function": "count_or", "inputs": 3, "comparison": "at_least", "threshold": 2}
    invoke(source, gui, [
        put("in-a", "81A"), put("in-b", "81B"), put("in-c", "81C"), put("out", "81D"),
        put("majority", "81", majority),
        *[connect(f"vote-{key}", f"in-{key}", "majority", index)
          for index, key in enumerate("abc", start=1)],
        connect("vote-result", "majority", "out", output_kind="output"),
    ])
    invoke(gui, ready, [
        place("in-a", 80, 70), place("in-b", 80, 170), place("in-c", 80, 270),
        place("majority", 285, 170), place("out", 470, 170),
        {"action": "publication", "publication": {
            "format": "a2", "designation": "ЛОГИКА-01", "object": "Учебный стенд",
            "title": "Схема автоматизации", "organization": "Лаборатория", "stage": "Р",
        }},
        *({"action": "manual_check", "rule": rule, "attestation": {
            "decision": "checked", "reviewer": "Test engineer",
        }} for rule in ("process_representation", "instrument_notation", "signal_presentation")),
    ], sheet)
    report = cli(binary, ready, "--sheet", sheet)
    (remote,) = mcp_reports(binary, ready, [{"sheet": sheet}])
    assert remote == report
    links = {link["id"]: link for link in report["sheets"][0]["composition"]["connections"]}
    assert links["vote-c"]["to_terminal"] == {"kind": "input", "number": 3}
    assert links["vote-result"]["from_terminal"] == {"kind": "output"}
    assert review(ready)["manual_checks_complete"]
    release = subprocess.run([binary, "fsa", "export", ready, "--sheet", sheet, "--output", pdf],
                             capture_output=True, text=True, check=True)
    (remote_export,) = mcp_reports(binary, ready, [{"sheets": [sheet]}], tool_name="fsa_export")
    assert remote_export["report"] == json.loads(release.stdout) and remote_export["report"]["ready"]
    assert pdf.read_bytes() == base64.b64decode(remote_export["pdf_base64"])

    invoke(ready, rejected, [connect("vote-c", "in-c", "majority", 2)])
    assert {item["code"] for item in review(rejected, False)["findings"]} >= {
        "logic_input_multiple_drivers", "logic_input_unconnected",
    }
    invoke(ready, rejected, [put("majority", "81", {**majority, "inputs": 2})])
    assert "logic_terminal_invalid" in {item["code"] for item in review(rejected, False)["findings"]}
    blocked_pdf = work / "binary-blocked.pdf"
    blocked = subprocess.run([binary, "fsa", "export", rejected, "--sheet", sheet, "--output", blocked_pdf],
                             capture_output=True, text=True)
    (blocked_remote,) = mcp_reports(binary, rejected, [{"sheets": [sheet]}], tool_name="fsa_export")
    assert blocked.returncode != 0 and not blocked_pdf.exists()
    assert blocked_remote == {"report": json.loads(blocked.stdout), "pdf_base64": None}

    timed = work / "binary-memory-timer.factory"
    branches = [
        connect("vote-a", "in-a", "majority", "set"),
        connect("vote-b", "in-b", "majority", "reset"),
        {"action": "delete_signal", "id": "vote-c"},
        connect("vote-result", "majority", "out", input_number=1, output_kind="output"),
        connect("complement", "majority", "low", output_kind="complement"),
        connect("delay-output", "out", "late", output_kind="output"),
    ]
    invoke(ready, timed, [
        put("majority", "81", {"function": "reset_dominant_memory"}),
        put("out", "81D", {"function": "on_delay", "duration_s": 2.5}),
        put("low", "81E"), put("late", "81F"), *branches,
    ])
    invoke(timed, timed, [place("low", 460, 270), place("late", 660, 170)], sheet)
    review(timed)
    timed_pdf = work / "binary-memory-timer-draft.pdf"
    subprocess.run([binary, "fsa", "export", timed, "--draft", "--sheet", sheet, "--output", timed_pdf],
                   stdout=subprocess.DEVNULL, check=True)

    gallery = work / "binary-catalog.factory"
    marks = [*catalog["functions"], *({**majority, "comparison": comparator} for comparator in catalog["comparisons"])]
    invoke(source, gallery, [put(f"logic-{index:02}", str(90 + index), logic)
                             for index, logic in enumerate(marks)])
    invoke(gallery, gallery, [place(f"logic-{index:02}", 100 + index % 5 * 205, 90 + index // 5 * 123)
                              for index in range(len(marks))], sheet)
    gallery_pdf = work / "binary-catalog-draft.pdf"
    subprocess.run([binary, "fsa", "export", gallery, "--draft", "--sheet", sheet, "--output", gallery_pdf],
                   stdout=subprocess.DEVNULL, check=True)
    if pdftotext := shutil.which("pdftotext"):
        text = subprocess.check_output([pdftotext, "-layout", gallery_pdf, "-"], text=True)
        for mark in ("OR", "NOR", "NOT", "PD", "DT", "GT", "LT", "S₀", "R₀", "≥2", ">2", "≤2", "<2", "=2", "≠2"):
            assert mark in text, (mark, text)
        timed_text = subprocess.check_output([pdftotext, "-layout", timed_pdf, "-"], text=True)
        assert all(mark in timed_text for mark in ("R₀", "GT", "2.5 s"))
    with ZipFile(ready) as updated, ZipFile(source) as baseline:
        assert updated.read("scene.json") == baseline.read("scene.json")
    print("CLI and MCP matched binary logic catalogue, terminal routing, diagnostics and vector PDF")


def compare_auxiliary_lines(binary, source, work):
    sheet = "variant/spds-expanded"
    project = work / "auxiliary-lines.factory"
    edits = work / "auxiliary-edits.json"
    catalog = json.loads(subprocess.check_output([binary, "fsa", "catalog"], text=True))["auxiliary_lines"]
    (remote_catalog,) = mcp_reports(binary, None, [{}], tool_name="fsa_catalog")
    assert catalog == remote_catalog["auxiliary_lines"]
    specs = [
        ("electrical", "right", {"kind": "electrical_supply", "supply": "230 V AC"}),
        ("air", "left", {"kind": "compressed_air_supply", "pressure_mpa": 0.14}),
        ("exhaust", "right", {"kind": "atmospheric_exhaust"}),
    ]
    assert catalog["kinds"] == [function["kind"] for _, _, function in specs]

    def edit(before, after, actions, *, subject=None):
        command = "edit-sheet" if subject else "edit"
        options = ["--sheet", subject] if subject else []
        arguments = {"factory_base64": base64.b64encode(before.read_bytes()).decode("ascii"), "actions": actions}
        if subject:
            arguments["sheet"] = subject
        edits.write_text(json.dumps(actions), encoding="utf-8")
        (remote,) = mcp_reports(binary, None, [arguments], tool_name="fsa_" + command.replace("-", "_"))
        subprocess.run([binary, "fsa", command, before, *options, "--actions", edits, "--output", after],
                       check=True, stdout=subprocess.DEVNULL)
        assert after.read_bytes() == base64.b64decode(remote["factory_base64"])

    def item(identifier):
        return {"kind": "device", "id": identifier}

    def put_line(identifier, target, side, function):
        return {"action": "put_auxiliary_line", "id": identifier, "line": {
            "item": item(target), "side": side, "length_mm": 18.0, "function": function,
        }}

    edit(source, project, [{"action": "put_device", "id": identifier, "device": {
        "name": identifier, "position": str(81 + index), "symbol": "field_instrument",
    }} for index, (identifier, _, _) in enumerate(specs)])
    lines = [put_line(identifier, identifier, side, function) for identifier, side, function in specs]
    edit(project, project, [
        *({"action": "position", "item": item(identifier), "center": [320, 100 + 115 * index]}
          for index, (identifier, _, _) in enumerate(specs)),
        *lines,
        {"action": "publication", "publication": {
            "format": "a2", "designation": "SUPPLY-01", "object": "Test stand", "title": "Auxiliary lines",
            "organization": "Laboratory", "stage": "R",
        }},
        *({"action": "manual_check", "rule": rule, "attestation": {"decision": "checked", "reviewer": "QA"}}
          for rule in ("process_representation", "instrument_notation", "signal_presentation")),
    ], subject=sheet)
    report = cli(binary, project)
    (remote,) = mcp_reports(binary, project, [{}])
    assert report == remote
    local = next(s for s in report["sheets"] if s["id"] == sheet)["diagram"]["composition_layout"]
    assert local["auxiliary_lines"] == {line["id"]: line["line"] for line in lines}
    other = next(s for s in report["sheets"] if s["id"] == "main")["diagram"]
    assert "auxiliary_lines" not in other.get("composition_layout", {})
    with ZipFile(project) as after, ZipFile(source) as before:
        assert after.read("scene.json") == before.read("scene.json")

    pdf = work / "auxiliary-lines.pdf"
    local = subprocess.check_output([binary, "fsa", "export", project, "--sheet", sheet, "--output", pdf], text=True)
    (remote,) = mcp_reports(binary, project, [{"sheets": [sheet]}], tool_name="fsa_export")
    vector = pdf.read_bytes()
    assert json.loads(local) == remote["report"] and remote["report"]["ready"]
    assert vector == base64.b64decode(remote["pdf_base64"])
    if pdftotext := shutil.which("pdftotext"):
        text = subprocess.check_output([pdftotext, "-layout", pdf, "-"], text=True)
        assert "230 V AC" in text and "0,14" in text
    pages = [zlib.decompress(vector[match.end():]) for match in re.finditer(
        rb"/Filter /FlateDecode\s*>>\s*stream\r?\n", vector,
    )]
    page = next(page for page in pages if page.startswith(b"1 0 0 -1 "))
    point = rb"(-?[\d.]+) (-?[\d.]+)"
    markers = re.compile(rb"(?m)^" + point + rb" m\n" + (point + rb" l\n") * 2
                         + rb"h\n1 1 1 rg\n0 0 0 RG\n[\d.]+ w\nB\n")
    triangles = [tuple(map(float, shape.groups())) for shape in markers.finditer(page)]
    air_marks = [(x1, x2) for x1, y1, x2, y2, x3, y3 in triangles
                 if x2 == x3 and math.isclose(y1, (y2 + y3) / 2, abs_tol=0.01)
                 and math.isclose(x1 - x2, 3.5 * 3.8, abs_tol=0.01)]
    assert len(air_marks) == 2 and air_marks[0] != air_marks[1]

    short = put_line("air", "air", "left", specs[1][2])
    short["line"]["length_mm"] = 2.0
    original = project.read_bytes()
    edits.write_text(json.dumps([short]), encoding="utf-8")
    invalid = subprocess.run([binary, "fsa", "edit-sheet", project, "--sheet", sheet,
                              "--actions", edits, "--output", project], capture_output=True, text=True)
    assert invalid.returncode != 0 and "line must be longer than its triangle" in invalid.stderr
    assert project.read_bytes() == original

    bad = work / "auxiliary-overlap.factory"
    edit(project, bad, [put_line("duplicate", "electrical", "right", specs[0][2])], subject=sheet)
    (review,) = mcp_reports(binary, bad, [{"sheet": sheet}], tool_name="fsa_review")
    assert [(entry["code"], entry["object"]["kind"]) for entry in review["findings"]] == [
        ("auxiliary_line_overlap", "auxiliary_line"),
    ]
    edit(bad, bad, [{"action": "delete_auxiliary_line", "id": "duplicate"}], subject=sheet)
    edit(bad, bad, [{"action": "delete_device", "id": "air"}])
    local = subprocess.run([binary, "fsa", "review", bad, "--sheet", sheet, "--strict"], capture_output=True, text=True)
    (remote,) = mcp_reports(binary, bad, [{"sheet": sheet}], tool_name="fsa_review")
    assert local.returncode != 0 and json.loads(local.stdout) == remote
    assert [(entry["code"], entry["object"]) for entry in remote["findings"]] == [
        ("auxiliary_line_target_unavailable", {"kind": "auxiliary_line", "id": "air"}),
    ]
    print("CLI and MCP matched auxiliary line operations, release diagnostics and working PDF")


def compare_signal_processing(binary, source, work):
    expanded = "variant/spds-expanded"
    project = work / "processing-gui.factory"
    changed = work / "processing-draft.factory"
    actions_file = work / "processing-actions.json"
    catalog = json.loads(subprocess.check_output([binary, "fsa", "catalog"], text=True))["signal_processing"]
    (remote_catalog,) = mcp_reports(binary, None, [{}], tool_name="fsa_catalog")
    assert catalog == remote_catalog["signal_processing"]
    assert len(catalog["functions"]) == 28
    assert "".join(kind["code"] for kind in catalog["signal_types"]) == "AHBIDOEPFR"

    def put(identifier, position, processing, limit=False):
        device = {
            "name": identifier, "position": position, "symbol": "digital_block",
            "signal_processing": processing,
        }
        if limit:
            device["designation"] = {"quantity": "P", "attributes": "Y", "limit": "H"}
        return {"action": "put_device", "id": identifier, "device": device}

    def edit(before, after, actions, sheet=None):
        command = "edit-sheet" if sheet else "edit"
        arguments = {"factory_base64": base64.b64encode(before.read_bytes()).decode("ascii"), "actions": actions}
        options = ["--sheet", sheet] if sheet else []
        if sheet:
            arguments["sheet"] = sheet
        actions_file.write_text(json.dumps(actions, ensure_ascii=False), encoding="utf-8")
        (remote,) = mcp_reports(binary, None, [arguments], tool_name="fsa_" + command.replace("-", "_"))
        subprocess.run([binary, "fsa", command, before, *options,
                        "--actions", actions_file, "--output", after], check=True)
        assert after.read_bytes() == base64.b64decode(remote["factory_base64"])

    def place(identifier, x, y):
        return {"action": "position", "item": {"kind": "device", "id": identifier}, "center": [x, y]}

    conversion = {"function": "convert", "parameter": {"kind": "conversion", "input": "current", "output": "pneumatic"}}
    nonlinear = {"function": "input_function", "definition": "M = X^2 + 4"}
    root = {"function": "root", "parameter": {"kind": "root", "degree": 3}}
    edit(source, project, [
        put("convert", "41A", conversion),
        put("nonlinear", "41B", nonlinear, limit=True),
        put("root", "41C", root),
        put("clamp", "41D", {"function": "upper_clamp", "parameter": {"kind": "clamp", "graphical": True}}),
        {"action": "put_signal", "id": "conversion-output", "signal": {
            "from": "convert", "to": "nonlinear", "kind": "pneumatic",
        }},
        {"action": "put_signal", "id": "nonlinear-output", "signal": {
            "from": "nonlinear", "to": "root", "kind": "electrical",
        }},
    ])
    edit(project, project, [
        place("convert", 150, 130), place("nonlinear", 340, 130), place("root", 530, 130),
        place("clamp", 340, 245),
        {"action": "publication", "publication": {
            "format": "a2", "designation": "СИГНАЛ-01", "object": "Учебный стенд",
            "title": "Схема автоматизации", "organization": "Лаборатория", "stage": "Р",
        }},
        *({"action": "manual_check", "rule": rule, "attestation": {
            "decision": "checked", "reviewer": "Test engineer",
        }} for rule in ("process_representation", "instrument_notation", "signal_presentation")),
    ], expanded)
    pdf = work / "processing-issued.pdf"
    local = subprocess.run([binary, "fsa", "export", project, "--sheet", expanded, "--output", pdf],
                           capture_output=True, text=True, check=True)
    (remote,) = mcp_reports(binary, project, [{"sheets": [expanded]}], tool_name="fsa_export")
    assert remote["report"] == json.loads(local.stdout) and remote["report"]["ready"]
    assert pdf.read_bytes() == base64.b64decode(remote["pdf_base64"])
    with ZipFile(project) as updated, ZipFile(source) as baseline:
        assert updated.read("scene.json") == baseline.read("scene.json")

    edit(project, changed, [put("nonlinear", "41B", {"function": "input_function"}, limit=True)])
    edit(changed, changed, [
        {"action": "route", "signal": "conversion-output", "waypoints": [[185, 118]]},
    ], expanded)
    blocked = subprocess.run([binary, "fsa", "review", changed, "--sheet", expanded, "--strict"],
                             capture_output=True, text=True)
    report = json.loads(blocked.stdout)
    (remote,) = mcp_reports(binary, changed, [{"sheet": expanded}], tool_name="fsa_review")
    assert blocked.returncode != 0 and remote == report
    assert {finding["code"] for finding in report["findings"]} == {
        "processing_definition_missing", "processing_annotation_overlap",
    }
    assert all(finding["clause"] == "ГОСТ 21.208-2013, А.1–А.2, таблица А.1" for finding in report["findings"])
    original = project.read_bytes()
    wrong = put("convert", "41A", {
        **conversion, "parameter": {"kind": "conversion", "input": "current", "output": "current"},
    })
    actions_file.write_text(json.dumps([wrong]), encoding="utf-8")
    result = subprocess.run([binary, "fsa", "edit", project, "--actions", actions_file, "--output", project],
                            capture_output=True, text=True)
    assert result.returncode != 0 and "signal-processing parameters do not match" in result.stderr
    assert project.read_bytes() == original

    gallery = work / "processing-catalog.factory"
    entries = [entry["default"] for entry in catalog["functions"]]
    edit(source, gallery, [put(f"function-{i:02}", str(100 + i), processing)
                           for i, processing in enumerate(entries)])
    edit(gallery, gallery, [place(f"function-{i:02}", 80 + i % 6 * 175, 72 + i // 6 * 100)
                            for i in range(len(entries))], expanded)
    gallery_pdf = work / "processing-catalog-draft.pdf"
    subprocess.run([binary, "fsa", "export", gallery, "--draft", "--sheet", expanded, "--output", gallery_pdf],
                   check=True, stdout=subprocess.DEVNULL)
    if pdftotext := shutil.which("pdftotext"):
        words = ElementTree.fromstring(subprocess.check_output([pdftotext, "-bbox", pdf, "-"]))
        positions = {word.text: float(word.attrib["xMin"])
                     for word in words.iter() if word.tag.endswith("}word")}
        assert positions["I/P"] > positions["41A"] and positions["f(x)"] > positions["41B"]
        gallery_text = subprocess.check_output([pdftotext, "-layout", gallery_pdf, "-"], text=True)
        for mark in ("Σ/n", "Δ", "÷", "∫", "d/d(t)", "f(x)", "f(t)", "max", "min", "∀", "HL"):
            assert mark in gallery_text, (mark, gallery_text)
    print("CLI and MCP matched conversion types, processing annotations, release diagnostics and vector PDF")


def compare_process_mounts(binary, source, work):
    project = work / "mounted.factory"
    actions_file = work / "mounts.json"
    pdf = work / "mounted.pdf"
    expanded = "variant/spds-expanded"
    circuit = {"number": 10, "name": "Расход воды", "function": "Контроль расхода"}
    pipe = {"from": "water", "from_port": 0, "to": "pump", "to_port": 0}
    flow = {"circuit": "water-flow", "position": "10А", "name": "Датчик расхода",
            "symbol": "field_instrument", "outline": "rectangle",
            "designation": {"quantity": "F", "attributes": "E"},
            "placement": {"kind": "in_communication", "anchor": {"pipe": pipe, "fraction": 0.432}}}
    temperature = {"circuit": "water-flow", "position": "10Б", "name": "Датчик расхода у теплообменника",
                   "symbol": "field_instrument", "designation": {"quantity": "F", "attributes": "E"},
                   "placement": {"kind": "on_equipment", "anchor": {
                       "part": "exchanger", "side": "top", "fraction": 0.92,
                   }}}

    def edit(archive, actions):
        (remote,) = mcp_reports(binary, archive, [{
            "factory_base64": base64.b64encode(archive.read_bytes()).decode("ascii"),
            "actions": actions,
        }], tool_name="fsa_edit")
        actions_file.write_text(json.dumps(actions), encoding="utf-8")
        subprocess.run([binary, "fsa", "edit", archive, "--actions", actions_file, "--output", project],
                       check=True)
        assert base64.b64decode(remote["factory_base64"]) == project.read_bytes()

    def review(sheet, fails):
        checked = subprocess.run([binary, "fsa", "review", project, "--sheet", sheet, "--strict"],
                                 capture_output=True, text=True)
        assert (checked.returncode != 0) == fails, checked.stdout
        report = json.loads(checked.stdout)
        assert mcp_reports(binary, project, [{"sheet": sheet}], tool_name="fsa_review") == [report]
        return report["findings"]

    edit(source, [
        {"action": "put_circuit", "id": "water-flow", "circuit": circuit},
        {"action": "put_device", "id": "flow", "device": flow},
        {"action": "put_device", "id": "temperature", "device": temperature},
    ])
    assert [finding["code"] for finding in review("main", True)] == ["overview_mount_ambiguous"]
    edit(project, [{"action": "put_circuit", "id": "water-flow",
                    "circuit": {**circuit, "overview_device": "flow"}}])
    actual = cli(binary, project)
    assert mcp_reports(binary, project, [{}]) == [actual]
    simple, detailed = actual["sheets"]
    [overview] = simple["process_mounts"]
    assert overview["item"] == {"kind": "circuit", "id": "water-flow"} and overview["device"] == "flow"
    installed = {mount["device"]: mount for mount in detailed["process_mounts"]}
    assert installed["flow"]["pipe"] == pipe and overview["center"] == installed["flow"]["center"]
    first, last = installed["flow"]["gap"]
    assert first[1] == last[1] and abs(last[0] - first[0]) == 54.0
    contact, rim = installed["temperature"]["lead"]
    assert installed["temperature"]["part"] == "exchanger"
    assert contact[0] == rim[0] and contact[1] - rim[1] == 23.0
    assert not review("main", False) and not review(expanded, False)
    subprocess.run([binary, "fsa", "export", project, "--draft", "--output", pdf],
                   check=True, stdout=subprocess.DEVNULL)
    (remote_pdf,) = mcp_reports(binary, project, [{"draft": True}], tool_name="fsa_export")
    assert base64.b64decode(remote_pdf["pdf_base64"]) == pdf.read_bytes()

    moved = {**flow, "placement": {"kind": "in_communication", "anchor": {"pipe": pipe, "fraction": 0.7}}}
    edit(project, [{"action": "put_device", "id": "flow", "device": moved}])
    assert cli(binary, project, "--sheet", "main")["sheets"][0]["process_mounts"][0]["center"] != overview["center"]
    broken = {**flow, "placement": {"kind": "in_communication", "anchor": {"pipe": {**pipe, "to": "removed-pump"}}}}
    edit(project, [{"action": "put_device", "id": "flow", "device": broken}])
    assert [finding["code"] for finding in review(expanded, True)] == ["mount_target_unavailable"]
    legacy = {**flow, "placement": {"kind": "in_communication", "reference": "Т1"}}
    edit(project, [{"action": "put_device", "id": "flow", "device": legacy}])
    assert [finding["code"] for finding in review(expanded, True)] == ["mount_target_unspecified"]

    edit(source, [
        {"action": "put_device", "id": identifier, "device": {
            "position": position, "name": identifier, "symbol": "field_instrument", "outline": outline,
        }} for identifier, position, outline in (
            ("source", "1A", "standard"), ("receiver", "1B", "standard"), ("obstacle", "1C", "rectangle"),
        )
    ] + [{"action": "put_signal", "id": "test-line", "signal": {
        "from": "source", "to": "receiver", "kind": "electrical",
    }}])

    def place_line(x):
        actions_file.write_text(json.dumps([
            {"action": "position", "item": {"kind": "device", "id": identifier}, "center": center}
            for identifier, center in (("source", [x, 175]), ("receiver", [x, 335]), ("obstacle", [620, 250]))
        ]), encoding="utf-8")
        subprocess.run([binary, "fsa", "edit-sheet", project, "--sheet", expanded,
                        "--actions", actions_file, "--output", project], check=True)

    place_line(640.17)
    [crossing] = review(expanded, True)
    assert crossing["code"] == "signal_through_symbol" and crossing["related"] == "obstacle"
    place_line(650.18)
    assert not review(expanded, False)

    edit(project, [{"action": "put_device", "id": "obstacle", "device": {
        "position": "1C", "name": "obstacle", "symbol": "field_instrument", "outline": "rectangle",
        "designation": {"quantity": "P", "attributes": "Y", "limit": "HH"},
    }}])
    place_line(660)
    [mark] = review(expanded, True)
    assert mark["code"] == "signal_through_instrument_detail" and mark["related"] == "obstacle"
    (work / "crossed-limit-mark.factory").write_bytes(project.read_bytes())

    actions_file.write_text(json.dumps([{
        "action": "local_signal_breaks", "signal": "test-line",
        "gaps": [{"departure": [660, 219], "arrival": [660, 268], "after_bends": 0}],
    }]), encoding="utf-8")
    subprocess.run([binary, "fsa", "edit-sheet", project, "--sheet", expanded,
                    "--actions", actions_file, "--output", project], check=True)
    assert not review(expanded, False)

    edit(project, [{"action": "put_device", "id": "obstacle", "device": {
        "position": "1C", "name": "obstacle", "symbol": "actuator_fail_closed",
    }}])
    actions_file.write_text(json.dumps([
        {"action": "local_signal_breaks", "signal": "test-line", "gaps": []},
        {"action": "position", "item": {"kind": "device", "id": "source"}, "center": [510, 275]},
        {"action": "position", "item": {"kind": "device", "id": "receiver"}, "center": [735, 275]},
    ]), encoding="utf-8")
    subprocess.run([binary, "fsa", "edit-sheet", project, "--sheet", expanded,
                    "--actions", actions_file, "--output", project], check=True)
    [stem] = review(expanded, True)
    assert stem["code"] == "signal_through_instrument_detail" and stem["related"] == "obstacle"
    place_line(658)
    assert not review(expanded, False)
    assert mcp_reports(binary, project, [{"sheet": expanded}]) == [
        cli(binary, project, "--sheet", expanded)
    ]
    print("CLI and MCP matched mounting, pipe gaps, and crossings of symbols, limit marks and actuator stems")


def compare_sheet_edits(binary, project, work):
    section = work / "section.factory"
    subprocess.run(
        [binary, "fsa", "create-sheet", project, "--id", "pressure-detail", "--name",
         "Pressure detail", "--view", "expanded", "--output", section],
        check=True,
    )
    source = base64.b64encode(project.read_bytes()).decode("ascii")
    (created,) = mcp_reports(binary, None, [{
        "factory_base64": source, "id": "pressure-detail", "name": "Pressure detail",
        "view": "expanded",
    }], tool_name="fsa_create_sheet")
    assert section.read_bytes() == base64.b64decode(created["factory_base64"])
    overview = cli(binary, section, "--sheet", "variant/spds-expanded")
    with ZipFile(project) as prior, ZipFile(section) as after:
        for name in prior.namelist():
            if name != "automation.json":
                assert prior.read(name) == after.read(name), name
    actions = [
        {"action": "scope", "scope": {"circuits": ["pressure"], "standalone": False}},
        {"action": "position", "item": {"kind": "device", "id": "transmitter"},
         "center": [280, 135]},
        {"action": "route", "signal": "controller-actuator", "waypoints": [[280, 135], [490, 210]]},
        {"action": "continuation", "signal": "controller-actuator",
         "continuation": {"number": 7, "sheet": "variant/missing"}},
    ]
    actions_file = work / "layout-actions.json"
    actions_file.write_text(json.dumps(actions), encoding="utf-8")
    changed = work / "layout.factory"
    sheet = "variant/pressure-detail"
    subprocess.run(
        [binary, "fsa", "edit-sheet", section, "--sheet", sheet,
         "--actions", actions_file, "--output", changed],
        check=True,
    )
    (updated,) = mcp_reports(binary, None, [{
        "factory_base64": base64.b64encode(section.read_bytes()).decode("ascii"),
        "sheet": sheet, "actions": actions,
    }], tool_name="fsa_edit_sheet")
    assert changed.read_bytes() == base64.b64decode(updated["factory_base64"])
    assert cli(binary, changed, "--sheet", "variant/spds-expanded") == overview
    view = cli(binary, changed, "--sheet", sheet)["sheets"][0]["composition"]
    centers = {item["item"]["id"]: item["center"] for item in view["items"]}
    assert centers["transmitter"] == [280, 135]
    assert "gauge" not in centers
    signal = next(link for link in view["connections"] if link["id"] == "controller-actuator")
    assert signal["waypoints"] == [[280, 135], [490, 210]]
    diagnostic = subprocess.run(
        [binary, "fsa", "review", changed, "--sheet", sheet, "--strict"],
        text=True, capture_output=True,
    )
    assert diagnostic.returncode != 0
    report = json.loads(diagnostic.stdout)
    (remote_report,) = mcp_reports(binary, None, [{
        "factory_base64": base64.b64encode(changed.read_bytes()).decode("ascii"), "sheet": sheet,
    }], tool_name="fsa_review")
    assert report == remote_report
    assert {"continuation_target", "signal_through_symbol"} <= {
        finding["code"] for finding in report["findings"]
    }
    assert {check["status"] for check in report["manual_checks"]} == {"pending"}

    def review_manual(path):
        return subprocess.run(
            [binary, "fsa", "review", path, "--sheet", sheet, "--require-manual-checks"],
            text=True, capture_output=True,
        )

    assert review_manual(changed).returncode != 0
    attestations = [
        {"action": "manual_check", "rule": check["rule"], "attestation": {
            "decision": "checked", "reviewer": "Test engineer",
        }} for check in report["manual_checks"]
    ]
    actions_file.write_text(json.dumps(attestations), encoding="utf-8")
    reviewed = work / "reviewed.factory"
    subprocess.run(
        [binary, "fsa", "edit-sheet", changed, "--sheet", sheet,
         "--actions", actions_file, "--output", reviewed], check=True,
    )
    (remote_reviewed,) = mcp_reports(binary, None, [{
        "factory_base64": base64.b64encode(changed.read_bytes()).decode("ascii"),
        "sheet": sheet, "actions": attestations,
    }], tool_name="fsa_edit_sheet")
    assert reviewed.read_bytes() == base64.b64decode(remote_reviewed["factory_base64"])
    current = review_manual(reviewed)
    assert current.returncode == 0, current.stderr
    assert json.loads(current.stdout)["manual_checks_complete"]

    incomplete = {"action": "manual_check", "rule": "signal_presentation", "attestation": {
        "decision": "not_applicable", "reviewer": "Test engineer",
    }}
    actions_file.write_text(json.dumps([incomplete]), encoding="utf-8")
    reviewed_bytes = reviewed.read_bytes()
    invalid_answer = subprocess.run(
        [binary, "fsa", "edit-sheet", reviewed, "--sheet", sheet,
         "--actions", actions_file, "--output", reviewed], capture_output=True, text=True,
    )
    assert invalid_answer.returncode != 0 and "with an explanation" in invalid_answer.stderr
    assert reviewed.read_bytes() == reviewed_bytes

    actions_file.write_text(json.dumps([{"action": "route", "signal": "controller-actuator",
                                        "waypoints": [[315, 145]]}]), encoding="utf-8")
    subprocess.run(
        [binary, "fsa", "edit-sheet", reviewed, "--sheet", sheet,
         "--actions", actions_file, "--output", reviewed], check=True,
    )
    stale = review_manual(reviewed)
    assert stale.returncode != 0
    assert {check["status"] for check in json.loads(stale.stdout)["manual_checks"]} == {"stale"}


def compare_pdf_exports(binary, source):
    with tempfile.TemporaryDirectory(prefix="factory-test-fsa-pdf-") as directory:
        root = Path(directory)
        pdf = root / "sheet.pdf"
        project = root / "publication.factory"
        actions = root / "publication.json"
        project.write_bytes(source.read_bytes())

        def export(*options):
            return subprocess.run(
                [binary, "fsa", "export", project, "--output", pdf, *options],
                text=True, capture_output=True,
            )

        blocked = export()
        assert blocked.returncode != 0 and not pdf.exists()
        blocked_report = json.loads(blocked.stdout)
        assert not blocked_report["ready"]
        assert len(blocked_report["missing_fields"]) == 10
        (remote_blocked,) = mcp_reports(binary, project, [{}], tool_name="fsa_export")
        assert remote_blocked == {"report": blocked_report, "pdf_base64": None}

        def set_sheet_format(sheet, page_format):
            settings = {"action": "publication", "publication": {
                "format": page_format, "designation": "ФСА-ТЕСТ-01", "object": "Нагрев воды паром",
                "title": "Схема автоматизации", "organization": "Лаборатория", "stage": "Р",
                "changes": [{"revision": "1", "document": "ФСА-01", "date": "14.12.26"}],
                "title_block": {"building": "Корпус Н-01", "customer": "Учебный заказчик ФСА",
                                "inventory_original": "FS-QA-101", "inventory_replaced": "FS-QA-89",
                                "archived_on": "2026-12-14",
                                "signatories": {"developer": {"surname": "Иванов", "date": "12.12.26"},
                                                "standards_reviewer": {"surname": "Погодина"}},
                                "approvals": [{"role": "ГИП", "surname": "Петров", "date": "2026-12-14"}]},
            }}
            reviews = [
                {"action": "manual_check", "rule": rule, "attestation": {
                    "decision": "checked", "reviewer": "Test engineer",
                }} for rule in ["process_representation", "instrument_notation", "signal_presentation"]
            ]
            (remote,) = mcp_reports(binary, None, [{
                "factory_base64": base64.b64encode(project.read_bytes()).decode("ascii"),
                "sheet": sheet, "actions": [settings, *reviews],
            }], tool_name="fsa_edit_sheet")
            actions.write_text(json.dumps([settings, *reviews]), encoding="utf-8")
            subprocess.run([binary, "fsa", "edit-sheet", project, "--sheet", sheet,
                            "--actions", actions, "--output", project], check=True)
            assert project.read_bytes() == base64.b64decode(remote["factory_base64"])

        sheet = "variant/spds-expanded"
        set_sheet_format("main", "a3")
        set_sheet_format(sheet, "a4")
        too_small = export("--sheet", sheet)
        assert too_small.returncode != 0 and not pdf.exists()
        too_small_report = json.loads(too_small.stdout)
        assert not too_small_report["ready"] and not too_small_report["missing_fields"]
        assert too_small_report["review"]["manual_checks_complete"]
        assert not too_small_report["review"]["findings"]
        overflow = too_small_report["sheets"][0]["overflow"]
        assert overflow["required_mm"][0] > overflow["available_mm"][0]
        assert overflow["suggested_format"] == "a3"
        (remote_small,) = mcp_reports(binary, project, [{"sheets": [sheet]}], tool_name="fsa_export")
        assert remote_small == {"report": too_small_report, "pdf_base64": None}
        small_draft = export("--draft", "--sheet", sheet)
        assert small_draft.returncode == 0 and pdf.exists()
        draft_sheet = json.loads(small_draft.stdout)["sheets"][0]
        assert draft_sheet["overflow"] == overflow and not json.loads(small_draft.stdout)["ready"]
        assert draft_sheet["drawing_mm_per_unit"] < 10 / 38
        assert pdf.read_bytes().startswith(b"%PDF-")

        set_sheet_format(sheet, "a2")
        released = export()
        assert released.returncode == 0, released.stderr
        report = json.loads(released.stdout)
        assert report["ready"] and not report["draft"]
        assert [page["dimensions_mm"] for page in report["sheets"]] == [[420, 297], [594, 420]]
        assert all("overflow" not in page for page in report["sheets"])
        assert all(abs(page["drawing_mm_per_unit"] - 10 / 38) < 1e-6 for page in report["sheets"])
        issued = pdf.read_bytes()
        assert issued.startswith(b"%PDF-")
        assert b"/PrintScaling /None" in issued
        assert b"/Subtype /Image" not in issued
        assert b"/Subtype /Link" in issued and b"/ToUnicode" in issued
        assert_printed_instrument_sizes(issued)
        assert_title_blocks(issued, [(420, 297, 55), (594, 420, 55)])
        (remote_release,) = mcp_reports(binary, project, [{}], tool_name="fsa_export")
        assert remote_release["report"] == report
        assert base64.b64decode(remote_release["pdf_base64"]) == issued

        sheet = "variant/spds-expanded"
        selected = export("--draft", "--language", "english", "--sheet", sheet)
        assert selected.returncode == 0, selected.stderr
        selected_report = json.loads(selected.stdout)
        assert selected_report["draft"] and [page["number"] for page in selected_report["sheets"]] == [2]
        (remote_selected,) = mcp_reports(binary, project, [{"draft": True, "language": "english", "sheets": [sheet]}],
                                         tool_name="fsa_export")
        assert remote_selected["report"] == selected_report
        assert base64.b64decode(remote_selected["pdf_base64"]) == pdf.read_bytes()
        assert b"/Subtype /Link" not in pdf.read_bytes()
        print("CLI and MCP matched vector PDF publication, selected pages and blocking reports")

        compact_source = source.with_name("production-cell.factory")
        project.write_bytes(compact_source.read_bytes())
        actions.write_text(json.dumps([{
            "action": "put_device", "id": "pressure-gauge",
            "device": {"name": "Pressure gauge", "position": "1A", "symbol": "field_instrument",
                       "designation": {"quantity": "P", "attributes": "I"}},
        }]), encoding="utf-8")
        subprocess.run([binary, "fsa", "edit", project, "--actions", actions, "--output", project],
                       check=True)
        subprocess.run([binary, "fsa", "create-sheet", project, "--id", "instrument", "--name",
                        "Pressure gauge", "--view", "expanded", "--output", project], check=True)
        compact_sheet = "variant/instrument"
        set_sheet_format(compact_sheet, "a4")
        compact = export("--sheet", compact_sheet)
        assert compact.returncode == 0, compact.stdout
        compact_report = json.loads(compact.stdout)
        assert compact_report["ready"] and compact_report["sheets"][0]["dimensions_mm"] == [210, 297]
        assert_printed_instrument_sizes(pdf.read_bytes(), page_count=1, expected=(10.0,))
        assert_title_blocks(pdf.read_bytes(), [(210, 297, 55)])


def assert_title_blocks(pdf, dimensions):
    """Measure the frame, form and mandatory additional columns in vector paths."""
    pages = [zlib.decompress(pdf[stream.end():]) for stream in re.finditer(
        rb"/Filter /FlateDecode\s*>>\s*stream\r?\n", pdf,
    )]
    pages = [page for page in pages if page.startswith(b"1 0 0 -1 ")]
    assert len(pages) == len(dimensions)
    size = rb"(-?[\d.]+)"
    line = re.compile(rb"(?m)^" + rb" ".join([size] * 2) + rb" m\n" + rb" ".join([size] * 2) + rb" l$")
    rect = re.compile(rb"(?m)^" + rb" ".join([size] * 4) + rb" re$")

    def path_in_mm(path):
        return tuple(round(float(point) * 25.4 / 72, 2) for point in path.groups())

    for page, (width, height, form_height) in zip(pages, dimensions):
        left, right, bottom = width - 190, width - 5, height - 5
        top = bottom - form_height
        lines = {path_in_mm(path) for path in line.finditer(page)}
        assert (20, 5, width - 25, height - 10) in {path_in_mm(path) for path in rect.finditer(page)}
        assert (left, top, right, top) in lines
        assert (left + 65, top, left + 65, bottom) in lines
        assert (8, bottom - 85, 8, bottom) in lines
        if form_height == 55:
            assert (left + 135, top + 25, left + 135, bottom) in lines
        else:
            assert (right - 10, top, right - 10, bottom) in lines


def assert_printed_instrument_sizes(pdf, page_count=2, expected=(5.0, 10.0)):
    """Measure circle diameters along the axes in every exported page's vector paths."""
    number = rb"(-?\d+(?:\.\d+)?)"
    circle = re.compile(number + rb" " + number + rb" m\n" + (
        rb"(?:-?[\d.]+ ){4}" + number + rb" " + number + rb" c\n"
    ) * 4 + rb"h\n")
    pages = [zlib.decompress(pdf[stream.end():]) for stream in re.finditer(
        rb"/Filter /FlateDecode\s*>>\s*stream\r?\n", pdf,
    )]
    pages = [page for page in pages if page.startswith(b"1 0 0 -1 ")]
    assert len(pages) == page_count
    for page in pages:
        matrix = re.search(rb"(?m)^" + number + rb" 0 0 \1 " + number + rb" " + number + rb" cm$", page)
        assert matrix is not None
        scale = float(matrix[1]) * 25.4 / 72
        diameters = []
        for path in circle.finditer(page):
            coordinates = list(map(float, path.groups()))
            x, y = coordinates[::2], coordinates[1::2]
            width, height = max(x) - min(x), max(y) - min(y)
            if abs(width - height) < 0.01:
                diameters.append(width * scale)
        for symbol_size in expected:
            assert any(abs(diameter - symbol_size) < 0.01 for diameter in diameters), diameters


def compare_drawing_technology(binary, source, work):
    project = work / "technology.factory"
    operations = work / "technology-actions.json"
    expanded = "variant/spds-expanded"

    def edit(archive, actions, sheet=None):
        action = "edit-sheet" if sheet else "edit"
        operations.write_text(json.dumps(actions), encoding="utf-8")
        command = [binary, "fsa", action, archive, "--actions", operations, "--output", project]
        params = {"actions": actions,
                  "factory_base64": base64.b64encode(archive.read_bytes()).decode("ascii")}
        if sheet:
            command += ["--sheet", sheet]
            params["sheet"] = sheet
        (remote,) = mcp_reports(binary, None, [params], tool_name="fsa_" + action.replace("-", "_"))
        subprocess.run(command, check=True)
        assert base64.b64decode(remote["factory_base64"]) == project.read_bytes()

    devices = [
        {"action": "put_device", "id": "pressure", "device": {
            "position": "20A", "name": "Давление", "symbol": "field_instrument",
            "placement": {"kind": "in_process_line", "line": "air"},
        }},
        {"action": "put_device", "id": "level", "device": {
            "position": "20B", "name": "Уровень", "symbol": "field_instrument",
            "placement": {"kind": "on_process_equipment", "equipment": "vessel", "side": "top"},
        }},
    ]
    line = {
        "kind": "air_duct", "reference": "В1",
        "from": {"equipment": "apparatus", "side": "right"},
        "to": {"equipment": "vessel", "side": "left"},
    }
    edit(source, [
        {"action": "put_process_equipment", "id": "apparatus", "equipment": {
            "kind": "apparatus", "reference": "А1", "name": "Аппарат",
        }},
        {"action": "put_process_equipment", "id": "vessel", "equipment": {
            "kind": "vessel", "reference": "Е1", "name": "Ёмкость",
        }},
        {"action": "put_process_line", "id": "air", "line": line},
        *devices,
    ])
    original_main, detail = cli(binary, project)["sheets"]
    assert detail["process_geometry"]["equipment"].keys() == {"apparatus", "vessel"}
    pressure = next(mount for mount in detail["process_mounts"] if mount["device"] == "pressure")
    level = next(mount for mount in detail["process_mounts"] if mount["device"] == "level")
    assert pressure["kind"] == "drawing_line" and pressure["line"] == "air"
    assert level["kind"] == "drawing_equipment" and level["equipment"] == "vessel"
    first, last = pressure["gap"]
    assert first[1] == last[1] and abs(first[0] - last[0]) == 38.0

    edit(project, [
        {"action": "process_position", "equipment": "vessel", "center": [320, -260]},
        {"action": "process_route", "line": "air", "waypoints": [[120, -162], [120, -260]]},
    ], expanded)
    report = cli(binary, project)
    assert mcp_reports(binary, project, [{}]) == [report]
    assert report["sheets"][0] == original_main
    after = report["sheets"][1]
    assert after["process_geometry"]["equipment"]["vessel"] == [320, -260]
    assert [120, -260] in after["process_geometry"]["lines"]["air"]
    assert level["center"] != next(mount for mount in after["process_mounts"] if mount["device"] == "level")["center"]
    with ZipFile(source) as original, ZipFile(project) as saved:
        assert original.read("scene.json") == saved.read("scene.json")
    pdf = work / "technology.pdf"
    subprocess.run([binary, "fsa", "export", project, "--draft", "--output", pdf],
                   check=True, stdout=subprocess.DEVNULL)
    (remote_pdf,) = mcp_reports(binary, project, [{"draft": True}], tool_name="fsa_export")
    assert base64.b64decode(remote_pdf["pdf_base64"]) == pdf.read_bytes()

    edit(project, [{"action": "process_scope", "equipment": ["vessel"]}], expanded)
    missing = subprocess.run([binary, "fsa", "review", project, "--sheet", expanded, "--strict"],
                             capture_output=True, text=True)
    assert missing.returncode != 0
    report = json.loads(missing.stdout)
    assert mcp_reports(binary, project, [{"sheet": expanded}], tool_name="fsa_review") == [report]
    assert any(finding["code"] == "mount_target_unavailable" and finding["related"] == "air"
               for finding in report["findings"])

    operations.write_text(json.dumps([{"action": "delete_process_equipment", "id": "vessel"}]),
                          encoding="utf-8")
    before = project.read_bytes()
    result = subprocess.run([binary, "fsa", "edit", project, "--actions", operations, "--output", project],
                            capture_output=True, text=True)
    assert result.returncode != 0 and "unknown FSA process equipment vessel at line air" in result.stderr
    assert project.read_bytes() == before
    print("CLI and MCP matched drawing-only equipment, lines, mounts, scopes and sheet edits")

    mixed = {
        "kind": "pipe",
        "reference": "Т7",
        "from": {"part": "pump", "direction": "outlet", "port": 0},
        "to": {"equipment": "vessel", "side": "bottom"},
    }
    edit(project, [{"action": "put_process_line", "id": "mixed", "line": mixed}])
    main_mixed, detail_mixed = cli(binary, project)["sheets"]
    original = detail_mixed["process_geometry"]["lines"]["mixed"][0]
    center = detail_mixed["diagram"]["nodes"]["pump"]["position"]
    assert original[0] - center[0] == 38.0 and original[1] == center[1]
    moved = [center[0] + 36, center[1] + 51]
    edit(project, [{"action": "scene_position", "part": "pump", "center": moved}], expanded)
    report = cli(binary, project)
    assert mcp_reports(binary, project, [{}]) == [report]
    assert report["sheets"][0] == main_mixed
    assert report["sheets"][1]["process_geometry"]["lines"]["mixed"][0] == [moved[0] + 38, moved[1]]
    with ZipFile(source) as original, ZipFile(project) as saved:
        assert original.read("scene.json") == saved.read("scene.json")

    # Keep a broken attachment in the draft and identify the owning line in both interfaces.
    invalid = {**mixed, "from": {**mixed["from"], "port": 4}}
    edit(project, [{"action": "put_process_line", "id": "mixed", "line": invalid}])
    assert "mixed" not in cli(binary, project, "--sheet", expanded)["sheets"][0]["process_geometry"]["lines"]
    missing = subprocess.run([binary, "fsa", "review", project, "--sheet", expanded, "--strict"],
                             capture_output=True, text=True)
    assert missing.returncode != 0
    report = json.loads(missing.stdout)
    assert mcp_reports(binary, project, [{"sheet": expanded}], tool_name="fsa_review") == [report]
    assert any(finding["code"] == "process_port_unavailable"
               and finding["object"] == {"kind": "process_line", "id": "mixed"}
               and finding["related"] == "pump:outlet:5"
               for finding in report["findings"])

    # A scene-to-scene graphic line also works without independent equipment.
    scene_line = {**mixed, "to": {"part": "exchanger", "direction": "inlet", "port": 1}}
    edit(source, [{"action": "put_process_line", "id": "scene-only", "line": scene_line}])
    report = cli(binary, project)
    assert report["sheets"][0]["process_geometry"]["equipment"] == {}
    assert "scene-only" in report["sheets"][0]["process_geometry"]["lines"]
    assert mcp_reports(binary, project, [{}]) == [report]
    print("CLI and MCP matched scene port connections, per-sheet movement and missing ports")

    # Preserve the ports while routing around a symbol placed between the endpoints.
    edit(source, [
        *({"action": "put_process_equipment", "id": key, "equipment": {
            "kind": "apparatus", "reference": key, "name": key,
        }} for key in ("apparatus", "block", "vessel")),
        {"action": "put_process_line", "id": "air", "line": line},
    ])
    edit(project, [
        {"action": "process_position", "equipment": key, "center": [x, -360]}
        for key, x in (("apparatus", 0), ("block", 200), ("vessel", 400))
    ], expanded)
    geometry = cli(binary, project, "--sheet", expanded)["sheets"][0]["process_geometry"]["lines"]["air"]
    assert geometry[0] == [35, -360] and geometry[-1] == [365, -360]
    assert any(abs(point[1] + 360) > 23 for point in geometry)
    report = subprocess.check_output([binary, "fsa", "review", project, "--sheet", expanded, "--strict"],
                                     text=True)
    assert not json.loads(report)["findings"]
    edit(project, [{"action": "process_route", "line": "air", "waypoints": [[200, -360]]}], expanded)
    crossed = subprocess.run([binary, "fsa", "review", project, "--sheet", expanded, "--strict"],
                             capture_output=True, text=True)
    assert crossed.returncode != 0
    report = json.loads(crossed.stdout)
    assert mcp_reports(binary, project, [{"sheet": expanded}], tool_name="fsa_review") == [report]
    [crossing] = report["findings"]
    assert crossing["code"] == "process_line_crosses_equipment" and crossing["related"] == "block"
    print("Automatic routes clear equipment and manual intersections are diagnosed")


def compare_pipeline_symbols(binary, source, work):
    expanded = "variant/spds-expanded"
    project = work / "fittings.factory"
    operations = work / "fittings.json"

    def edit(source_archive, actions, sheet=None):
        invocation = "edit-sheet" if sheet else "edit"
        operations.write_text(json.dumps(actions), encoding="utf-8")
        argv = [binary, "fsa", invocation, source_archive, "--actions", operations, "--output", project]
        params = {
            "factory_base64": base64.b64encode(source_archive.read_bytes()).decode("ascii"),
            "actions": actions,
        }
        if sheet:
            argv += ["--sheet", sheet]
            params["sheet"] = sheet
        (remote,) = mcp_reports(binary, None, [params], tool_name="fsa_" + invocation.replace("-", "_"))
        subprocess.run(argv, check=True)
        assert base64.b64decode(remote["factory_base64"]) == project.read_bytes()

    catalog = json.loads(subprocess.check_output([binary, "fsa", "catalog"], text=True))
    assert mcp_reports(binary, None, [{}], tool_name="fsa_catalog") == [catalog]
    fitting_items = {
        "shutoff_valve": "1а", "angle_shutoff_valve": "1б", "three_way_valve": "2",
        "control_valve": "3а", "angle_control_valve": "3б",
        "check_valve": "4а", "angle_check_valve": "4б", "gate_valve": "9", "butterfly_valve": "10",
        "plug_valve": "11а", "angle_plug_valve": "11б", "three_way_plug_valve": "12а",
        "three_way_t_plug_valve": "12б", "three_way_l_plug_valve": "12в",
    }
    catalog_symbols = {symbol["kind"]: symbol for symbol in catalog["process_equipment"]
                       if symbol["standard"] == "ГОСТ 2.785-70"}
    assert {key: symbol["item"] for key, symbol in catalog_symbols.items()} == fitting_items
    assert catalog_symbols["control_valve"]["connection_sides"] == ["left", "right"]
    assert catalog_symbols["angle_control_valve"]["connection_sides"] == ["left", "bottom"]
    assert catalog_symbols["check_valve"]["inlet_to_outlet"] == ["right", "left"]
    assert catalog_symbols["angle_check_valve"]["inlet_to_outlet"] == ["bottom", "left"]
    assert catalog_symbols["three_way_t_plug_valve"]["connection_sides"] == ["left", "right", "bottom"]

    line = {
        "kind": "pipe", "reference": "Т-84",
        "from": {"equipment": "angle", "side": "bottom"},
        "to": {"equipment": "vessel", "side": "right"},
    }
    edit(source, [
        *({"action": "put_process_equipment", "id": key, "equipment": {
            "kind": kind, "reference": reference, "name": name,
        }} for key, kind, reference, name in (
            ("angle", "angle_shutoff_valve", "К1", "Угловой вентиль"),
            ("gate", "gate_valve", "З1", "Задвижка"),
            ("vessel", "vessel", "Е5", "Резервуар"),
        )),
        {"action": "put_process_line", "id": "branch", "line": line},
        {"action": "put_device", "id": "gate-gauge", "device": {
            "position": "57А", "name": "Контроль положения", "symbol": "field_instrument",
            "placement": {"kind": "on_process_equipment", "equipment": "gate", "side": "top"},
        }},
    ])
    main_before = cli(binary, project)["sheets"][0]
    edit(project, [
        *({"action": "process_position", "equipment": identifier, "center": center}
          for identifier, center in (("angle", [-100, -360]), ("gate", [160, -360]), ("vessel", [-340, -360]))),
        {"action": "process_rotation", "equipment": "angle", "rotation": "r90"},
        {"action": "process_rotation", "equipment": "gate", "rotation": "r90"},
    ], expanded)
    report = cli(binary, project)
    assert mcp_reports(binary, project, [{}]) == [report]
    assert report["sheets"][0] == main_before
    sheet = report["sheets"][1]
    geometry = sheet["process_geometry"]
    assert geometry["symbols"]["angle"] == {
        "kind": "angle_shutoff_valve", "rotation": "r90",
        "ports": [{"side": "left", "position": [-100, -382]},
                  {"side": "bottom", "position": [-122, -360]}],
    }
    assert geometry["lines"]["branch"][0] == [-122, -360]
    [gate] = sheet["process_mounts"]
    assert gate["lead"][0] == [173, -360] and gate["lead"][1] == [196, -360]
    with ZipFile(source) as original, ZipFile(project) as changed:
        assert original.read("scene.json") == changed.read("scene.json")

    pdf = work / "fittings.pdf"
    subprocess.run([binary, "fsa", "export", project, "--sheet", expanded, "--draft", "--output", pdf],
                   check=True, stdout=subprocess.DEVNULL)
    (remote_pdf,) = mcp_reports(binary, project, [{"sheets": [expanded], "draft": True}], tool_name="fsa_export")
    assert base64.b64decode(remote_pdf["pdf_base64"]) == pdf.read_bytes()

    unavailable = {**line, "from": {"equipment": "angle", "side": "top"}}
    edit(project, [{"action": "put_process_line", "id": "branch", "line": unavailable}])
    failed = subprocess.run([binary, "fsa", "review", project, "--sheet", expanded, "--strict"],
                            capture_output=True, text=True)
    assert failed.returncode != 0
    diagnostics = json.loads(failed.stdout)
    assert mcp_reports(binary, project, [{"sheet": expanded}], tool_name="fsa_review") == [diagnostics]
    assert any(finding["code"] == "process_port_unavailable" and finding["related"] == "angle:top"
               for finding in diagnostics["findings"])
    print("CLI and MCP matched pipeline symbols, rotated ports, attachments, diagnostics and PDF")


def compare_process_machines(binary, source, work):
    project = work / "process-machines.factory"
    bad = work / "process-machine-ports.factory"
    operations = work / "machine-actions.json"
    pdf = work / "process-machines.pdf"
    expanded = "variant/spds-expanded"

    def edit(before, after, actions, sheet=None):
        verb = "edit-sheet" if sheet else "edit"
        operations.write_text(json.dumps(actions, ensure_ascii=False), encoding="utf-8")
        params = {"actions": actions, "factory_base64": base64.b64encode(before.read_bytes()).decode("ascii")}
        options = ["--sheet", sheet] if sheet else []
        if sheet:
            params["sheet"] = sheet
        subprocess.run([binary, "fsa", verb, before, *options, "--actions", operations, "--output", after],
                       stdout=subprocess.DEVNULL, check=True)
        (remote,) = mcp_reports(binary, None, [params], tool_name="fsa_" + verb.replace("-", "_"))
        assert base64.b64decode(remote["factory_base64"]) == after.read_bytes()

    def equipment(identifier, kind, mark, name):
        return {"action": "put_process_equipment", "id": identifier,
                "equipment": {"kind": kind, "reference": mark, "name": name}}

    def line(identifier, kind, mark, start, end):
        endpoint = lambda side: {"equipment": side[0], "side": side[1]}
        return {"action": "put_process_line", "id": identifier, "line": {
            "kind": kind, "reference": mark, "from": endpoint(start), "to": endpoint(end),
        }}

    machines = [
        ("fixed", "hydraulic_pump", "Н-11", "Насос постоянной подачи", [-440, -570]),
        ("reverse", "reversible_hydraulic_pump", "Н-12", "Реверсивный насос", [-190, -570]),
        ("variable", "variable_hydraulic_pump", "Н-13", "Регулируемый насос", [70, -570]),
        ("variable-reverse", "reversible_variable_hydraulic_pump", "Н-14", "Регулируемый реверсивный насос", [390, -570]),
        ("radial", "centrifugal_pump", "Н-15", "Насос подпитки", [-350, -350]),
        ("jet", "jet_pump", "Н-16", "Струйный насос", [-345, -178]),
        ("compressor", "compressor", "К-11", "Компрессор общей линии", [120, -225]),
        ("fan", "centrifugal_fan", "В-11", "Центробежный вентилятор", [350, -225]),
        ("axial", "axial_fan", "В-12", "Осевой вентилятор", [620, -234.5]),
    ]
    catalog = json.loads(subprocess.check_output([binary, "fsa", "catalog"]))
    assert mcp_reports(binary, None, [{}], tool_name="fsa_catalog") == [catalog]
    entries = {entry["kind"]: entry for entry in catalog["process_equipment"] if entry["standard"] == "ГОСТ 2.782-96"}
    assert set(entries) == {kind for _, kind, *_ in machines}
    assert entries["centrifugal_pump"]["outlets"] == ["top"]
    assert entries["jet_pump"]["inlets"] == ["left", "top"]
    assert entries["compressor"]["connection_sides"] == ["right"]
    assert "inlets" not in entries["reversible_hydraulic_pump"]

    edit(source, project, [
        *(equipment(identifier, kind, mark, name) for identifier, kind, mark, name, _ in machines),
        equipment("reservoir", "vessel", "Е-11", "Резервуар подпитки"),
        line("feed", "pipe", "Т-11", ("radial", "top"), ("reservoir", "left")),
        line("gas", "gas_duct", "Г-11", ("compressor", "right"), ("fan", "left")),
        line("air", "air_duct", "ВК-11", ("fan", "right"), ("axial", "left")),
        {"action": "put_device", "id": "pump-sensor", "device": {
            "position": "19А", "name": "Датчик насоса", "symbol": "field_instrument",
            "placement": {"kind": "on_process_equipment", "equipment": "radial", "side": "right"},
        }},
    ])
    before = cli(binary, project, "--sheet", "main")
    edit(project, project, [
        *({"action": "process_position", "equipment": identifier, "center": center}
          for identifier, *_, center in machines),
        {"action": "process_position", "equipment": "reservoir", "center": [0, -331]},
        {"action": "process_rotation", "equipment": "radial", "rotation": "r90"},
        {"action": "publication", "publication": {
            "format": "a1", "designation": "АТХ-11", "title": "Насосы и вентиляторы",
            "object": "Учебный стенд", "organization": "QA", "stage": "Р",
        }},
        *({"action": "manual_check", "rule": rule, "attestation": {"decision": "checked", "reviewer": "QA"}}
          for rule in ("process_representation", "instrument_notation", "signal_presentation")),
    ], expanded)
    assert cli(binary, project, "--sheet", "main") == before
    inspected = cli(binary, project, "--sheet", expanded)
    assert mcp_reports(binary, project, [{"sheet": expanded}]) == [inspected]
    sheet = inspected["sheets"][0]
    geometry = sheet["process_geometry"]
    assert len(geometry["symbols"]) == len(machines)
    assert geometry["symbols"]["radial"] == {"kind": "centrifugal_pump", "rotation": "r90", "ports": [
        {"side": "left", "position": [-350, -369], "direction": "inlet"},
        {"side": "top", "position": [-324, -331], "direction": "outlet"},
    ]}
    assert geometry["lines"]["feed"][0] == [-324, -331]
    assert geometry["lines"]["gas"][-1] == [319, -225]
    assert geometry["lines"]["air"][0] == [381, -234.5]
    [mount] = sheet["process_mounts"]
    assert mount["lead"] == [[-350, -331], [-350, -308]]

    def review(archive, blocked):
        result = subprocess.run([binary, "fsa", "review", archive, "--sheet", expanded, "--strict"],
                                capture_output=True, text=True)
        assert (result.returncode != 0) == blocked, result.stdout
        report = json.loads(result.stdout)
        assert mcp_reports(binary, archive, [{"sheet": expanded}], tool_name="fsa_review") == [report]
        return report

    assert review(project, False)["manual_checks_complete"]
    report = json.loads(subprocess.check_output([binary, "fsa", "export", project, "--sheet", expanded, "--output", pdf]))
    assert report["ready"]
    (exported,) = mcp_reports(binary, project, [{"sheets": [expanded]}], tool_name="fsa_export")
    assert base64.b64decode(exported["pdf_base64"]) == pdf.read_bytes()
    if pdftotext := shutil.which("pdftotext"):
        words = subprocess.check_output([pdftotext, "-layout", pdf, "-"], text=True)
        assert all(mark in words and name in words for _, _, mark, name, _ in machines)

    edit(project, bad, [
        line("feed", "pipe", "Т-11", ("radial", "right"), ("reservoir", "left")),
        line("air", "air_duct", "ВК-11", ("fan", "right"), ("axial", "right")),
    ])
    problems = review(bad, True)["findings"]
    assert {(problem["code"], problem["object"]["id"], problem.get("related")) for problem in problems} >= {
        ("process_port_unavailable", "feed", "radial:right"),
        ("process_port_direction", "air", "axial:right"),
    }
    blocked = work / "blocked-machine-ports.pdf"
    invalid = subprocess.run([binary, "fsa", "export", bad, "--sheet", expanded, "--output", blocked],
                             capture_output=True, text=True)
    assert invalid.returncode != 0 and not blocked.exists()
    with ZipFile(source) as original, ZipFile(project) as saved:
        assert original.read("scene.json") == saved.read("scene.json")
    print("CLI and MCP matched GOST 2.782 machine symbols, port directions, rotating taps and working PDF")


def compare_circuit_positions(binary, source, work):
    draft = work / "circuit-positions-draft.factory"
    project = work / "circuit-positions.factory"
    operations = work / "positions.json"
    expanded = "variant/spds-expanded"

    def edit(before, output, actions, sheet=None):
        operation = "edit-sheet" if sheet else "edit"
        params = {"factory_base64": base64.b64encode(before.read_bytes()).decode("ascii"), "actions": actions}
        arguments = ["--sheet", sheet] if sheet else []
        if sheet:
            params["sheet"] = sheet
        operations.write_text(json.dumps(actions, ensure_ascii=False), encoding="utf-8")
        subprocess.run([binary, "fsa", operation, before, *arguments, "--actions", operations, "--output", output],
                       check=True)
        (remote,) = mcp_reports(binary, None, [params], tool_name="fsa_" + operation.replace("-", "_"))
        assert base64.b64decode(remote["factory_base64"]) == output.read_bytes()

    def device(identifier, position):
        return {"action": "put_device", "id": identifier, "device": {
            "circuit": "position-check", "position": position, "name": identifier, "symbol": "field_instrument",
        }}

    fixtures = [
        ("sensor", "61Б", [130, 95]), ("receiver", "61А", [350, 95]),
        ("wrong-number", "60В", [580, 95]), ("lowercase", "61г", [800, 95]),
        ("feedback-source", "61Е", [130, 245]), ("feedback-target", "61Д", [350, 245]),
        ("wrong-quantity", "T17", [580, 245]), ("alternative", "Р18", [800, 245]),
    ]
    edit(source, draft, [
        {"action": "put_circuit", "id": "position-check", "circuit": {
            "number": 61, "name": "Позиции приборов", "function": "Контроль давления",
            "overview_designation": {"quantity": "P", "attributes": "I"},
        }},
        *(device(identifier, mark) for identifier, mark, _ in fixtures),
        *({"action": "put_signal", "id": identifier, "signal": {"from": sender, "to": receiver, "kind": "electrical"}}
          for identifier, sender, receiver in (
              ("measurement", "sensor", "receiver"),
              ("feedback-out", "feedback-source", "feedback-target"),
              ("feedback-return", "feedback-target", "feedback-source"),
          )),
    ])
    checks = [{"action": "manual_check", "rule": rule, "attestation": {"decision": "checked", "reviewer": "QA"}}
              for rule in ("process_representation", "instrument_notation", "signal_presentation")]
    edit(draft, draft, [
        *({"action": "position", "item": {"kind": "device", "id": identifier}, "center": center}
          for identifier, _, center in fixtures),
        {"action": "route", "signal": "feedback-return", "waypoints": [[350, 330], [130, 330]]},
        {"action": "publication", "publication": {
            "format": "a1", "designation": "FSA-061", "object": "Steam water heating",
            "title": "Instrument positions", "organization": "QA", "stage": "R",
        }},
        *checks,
    ], expanded)

    def review(archive, sheet, expected_exit):
        command = subprocess.run([binary, "fsa", "review", archive, "--sheet", sheet, "--strict"],
                                 capture_output=True, text=True)
        assert (command.returncode != 0) == expected_exit, command.stdout
        report = json.loads(command.stdout)
        assert mcp_reports(binary, archive, [{"sheet": sheet}], tool_name="fsa_review") == [report]
        return report

    assert not review(draft, "main", False)["findings"]
    findings = review(draft, expanded, True)["findings"]
    assert {(item["code"], item["object"]["id"]["id"], item.get("related")) for item in findings} == {
        ("circuit_position_number", "wrong-number", "61"),
        ("circuit_position_format", "lowercase", None),
        ("circuit_position_quantity", "wrong-quantity", "P"),
        ("circuit_position_signal_order", "receiver", "61Б → 61А"),
    }
    assert all(finding["clause"] == "ГОСТ 21.408-2013, 5.3.6.3" for finding in findings)
    pdf = work / "circuit-positions.pdf"
    denied = subprocess.run([binary, "fsa", "export", draft, "--sheet", expanded, "--output", pdf],
                            capture_output=True, text=True)
    assert denied.returncode != 0 and not pdf.exists()
    assert json.loads(denied.stdout)["review"]["findings"] == findings

    edit(draft, project, [device("sensor", "61А"), device("receiver", "61Б"),
                          device("wrong-number", "61В"), device("lowercase", "61Г"),
                          device("wrong-quantity", "P17")])
    assert not review(project, expanded, False)["manual_checks_complete"]
    edit(project, project, checks, expanded)
    assert json.loads(subprocess.check_output([binary, "fsa", "export", project, "--sheet", expanded,
                                               "--output", pdf]))["ready"]
    (remote_pdf,) = mcp_reports(binary, project, [{"sheets": [expanded]}], tool_name="fsa_export")
    assert base64.b64decode(remote_pdf["pdf_base64"]) == pdf.read_bytes()
    mixed_suffixes = work / "circuit-positions-mixed-suffixes.factory"
    edit(project, mixed_suffixes, [device("sensor", "61ВА")])
    assert not review(mixed_suffixes, expanded, False)["findings"]
    with ZipFile(source) as original, ZipFile(project) as saved:
        assert original.read("scene.json") == saved.read("scene.json")
    print("CLI and MCP matched circuit positions, signal order, feedback, and working PDF")


def compare_designation_rules(binary, source, work):
    project = work / "designation-rules.factory"
    draft = work / "designation-rules-original.factory"
    edit_path = work / "designation-rules.json"
    sheet = "variant/spds-expanded"

    def edit(before, output, actions, target=None):
        tool = "edit-sheet" if target else "edit"
        arguments = {"actions": actions, "factory_base64": base64.b64encode(before.read_bytes()).decode("ascii")}
        options = ["--sheet", target] if target else []
        if target:
            arguments["sheet"] = target
        (remote,) = mcp_reports(binary, None, [arguments], tool_name="fsa_" + tool.replace("-", "_"))
        edit_path.write_text(json.dumps(actions), encoding="utf-8")
        subprocess.run([binary, "fsa", tool, before, *options, "--actions", edit_path, "--output", output],
                       check=True)
        assert base64.b64decode(remote["factory_base64"]) == output.read_bytes()

    def instrument(identifier, position, quantity=None, *, circuit=None, symbol="field_instrument", **notation):
        device = {"position": position, "name": identifier, "symbol": symbol, "circuit": circuit}
        if quantity is not None:
            device["designation"] = {"quantity": quantity, **notation}
        return {"action": "put_device", "id": identifier, "device": device}

    flow = {"number": 97, "name": "Water flow", "function": "Monitoring",
            "overview_designation": {"quantity": "F", "attributes": "I"}}
    level = {"number": 98, "name": "Tank level", "function": "Monitoring"}
    edit(source, project, [
        {"action": "put_circuit", "id": "flow-check", "circuit": flow},
        {"action": "put_circuit", "id": "level-check", "circuit": level},
        instrument("flow-receiver", "97A", "P", circuit="flow-check", attributes="I"),
        instrument("manual-control", "97B", "H", circuit="flow-check", attributes="S"),
        instrument("event", "97C", "Y", circuit="flow-check", functions="A"),
        instrument("level-meter", "98A", "L", circuit="level-check", attributes="T"),
        instrument("level-receiver", "98B", "T", circuit="level-check", attributes="I"),
        instrument("safety-pressure", "99A", "P", symbol="field_safety_device", modifier="S"),
        instrument("safety-level", "99B", symbol="panel_safety_device"),
        instrument("self-acting", "100", "P", modifier="S"),
    ])
    checks = [{"action": "manual_check", "rule": rule, "attestation": {"decision": "checked", "reviewer": "QA"}}
              for rule in ("process_representation", "instrument_notation", "signal_presentation")]
    publication = {"action": "publication", "publication": {
        "format": "a1", "designation": "FSA-097", "object": "Steam water heating",
        "title": "Notation review", "organization": "QA", "stage": "R",
    }}
    edit(project, draft, [publication, *checks], sheet)

    def review(archive, target, ready):
        local = subprocess.run([binary, "fsa", "review", archive, "--sheet", target, "--strict"],
                               capture_output=True, text=True)
        assert (local.returncode == 0) == ready, local.stdout
        report = json.loads(local.stdout)
        assert mcp_reports(binary, archive, [{"sheet": target}], tool_name="fsa_review") == [report]
        return report

    for target in ("main", sheet):
        findings = review(draft, target, False)["findings"]
        assert {(item["code"], item["object"]["id"]["id"], item.get("related"))
                for item in findings if item["blocking"]} == {
            ("designation_quantity_mismatch", "flow-receiver", "F"),
            ("circuit_measured_quantity_ambiguous", "level-check", "L / T"),
            ("safety_designation_uses_self_acting_modifier", "safety-pressure", None),
            ("safety_designation_missing_modifier", "safety-level", None),
        }
    assert review(draft, sheet, False)["manual_checks_complete"]
    pdf = work / "designation-rules.pdf"
    rejected = subprocess.run([binary, "fsa", "export", draft, "--sheet", sheet, "--output", pdf],
                              text=True, capture_output=True)
    assert rejected.returncode != 0 and not pdf.exists()
    rejected = json.loads(rejected.stdout)
    assert not rejected["ready"] and "overflow" not in rejected["sheets"][0]

    edit(draft, project, [
        instrument("flow-receiver", "97A", "F", circuit="flow-check", attributes="I"),
        {"action": "put_circuit", "id": "level-check", "circuit": {
            **level, "overview_designation": {"quantity": "L", "attributes": "I"},
        }},
        instrument("level-receiver", "98B", "L", circuit="level-check", attributes="I"),
        instrument("safety-pressure", "99A", "P", symbol="field_safety_device", modifier="Z"),
        instrument("safety-level", "99B", "L", symbol="panel_safety_device", modifier="Z"),
    ])
    assert not review(project, sheet, True)["manual_checks_complete"]
    edit(project, project, checks, sheet)
    assert review(project, sheet, True)["manual_checks_complete"]
    assert json.loads(subprocess.check_output([binary, "fsa", "export", project, "--sheet", sheet,
                                               "--output", pdf]))["ready"]
    (remote,) = mcp_reports(binary, project, [{"sheets": [sheet]}], tool_name="fsa_export")
    assert base64.b64decode(remote["pdf_base64"]) == pdf.read_bytes()
    with ZipFile(source) as original, ZipFile(project) as saved:
        assert original.read("scene.json") == saved.read("scene.json")
    print("CLI and MCP matched circuit quantity and SIS findings, corrections, and working PDF")


def compare_designation_notes(binary, source, work):
    project = work / "designation-notes.factory"
    actions_path = work / "designation-notes.json"
    expanded = "variant/spds-expanded"

    def edit(before, actions, target=None):
        command = "edit-sheet" if target else "edit"
        options = ["--sheet", target] if target else []
        params = {"factory_base64": base64.b64encode(before.read_bytes()).decode("ascii"), "actions": actions}
        if target:
            params["sheet"] = target
        (remote,) = mcp_reports(binary, None, [params], tool_name="fsa_" + command.replace("-", "_"))
        actions_path.write_text(json.dumps(actions), encoding="utf-8")
        subprocess.run([binary, "fsa", command, before, *options, "--actions", actions_path, "--output", project],
                       check=True)
        assert base64.b64decode(remote["factory_base64"]) == project.read_bytes()

    analysis = {"analyzer_type": "IR-700", "parameter": "CO2", "range": "0-20 vol%"}
    overview = {"quantity": "A", "attributes": "I", "explanation": "Gas concentration · infrared analysis · 0-20 vol%"}
    analyzer = {"circuit": "quality", "position": "94A", "name": "Analyzer", "symbol": "field_instrument",
                "designation": {"quantity": "A", "attributes": "T", "analysis": analysis}}
    edit(source, [
        {"action": "put_circuit", "id": "quality", "circuit": {"number": 94, "name": "Quality",
            "function": "Measurement", "overview_designation": overview}},
        {"action": "put_device", "id": "analyzer", "device": analyzer},
        {"action": "put_device", "id": "gauge", "device": {"position": "95A", "name": "Gauge",
            "symbol": "field_instrument", "designation": {"quantity": "P", "attributes": "I"}}},
        {"action": "put_device", "id": "legacy-analyzer", "device": {"position": "96A", "name": "Analyzer B",
            "symbol": "field_instrument", "designation": {"quantity": "A", "explanation": "Electrode pH 0-14"}}},
    ])
    report = cli(binary, project)
    assert mcp_reports(binary, project, [{}]) == [report]
    assert report["design"]["circuits"]["quality"]["overview_designation"] == overview
    assert report["design"]["devices"]["analyzer"]["designation"]["analysis"] == analysis
    with ZipFile(source) as original, ZipFile(project) as changed:
        assert original.read("scene.json") == changed.read("scene.json")

    def place(identifier, center):
        return {"action": "position", "item": {"kind": "device", "id": identifier}, "center": center}

    edit(project, [place("analyzer", [160, 100]), place("gauge", [580, 100]),
                   place("legacy-analyzer", [160, 220])], expanded)
    edit(project, [{"action": "position", "item": {"kind": "circuit", "id": "quality"}, "center": [160, 95]},
                   place("gauge", [545, 95]), place("legacy-analyzer", [160, 220])], "main")
    checks = [{"action": "manual_check", "rule": rule, "attestation": {"decision": "checked", "reviewer": "QA"}}
              for rule in ("process_representation", "instrument_notation", "signal_presentation")]
    for sheet in ("main", expanded):
        publication = {"action": "publication", "publication": {
            "format": "a2", "designation": "FSA-094", "object": "Steam water heating",
            "title": "Instrument designations", "organization": "QA", "stage": "R",
        }}
        edit(project, [publication, *checks], sheet)
    pdf = work / "designation-notes.pdf"
    published = json.loads(subprocess.check_output([binary, "fsa", "export", project, "--sheet", "main",
                                                   "--sheet", expanded, "--output", pdf]))
    assert published["ready"] and not published["draft"]
    (remote,) = mcp_reports(binary, project, [{"sheets": ["main", expanded]}], tool_name="fsa_export")
    assert remote["report"] == published
    assert base64.b64decode(remote["pdf_base64"]) == pdf.read_bytes()
    if pdftotext := shutil.which("pdftotext"):
        xml = ElementTree.fromstring(subprocess.check_output([pdftotext, "-bbox", pdf, "-"]))
        simple, detail = [{word.text: float(word.attrib["xMin"]) for word in page.findall("{*}word")}
                          for page in xml.findall(".//{*}page")]
        assert simple["Gas"] > simple["AI"] and "IR-700" not in simple
        assert detail["IR-700"] > detail["AT"] and {"CO2", "0-20", "vol%"} <= detail.keys()
        assert "Gas" not in detail and "Electrode" in detail

    edit(project, [place("gauge", [210, 107])], expanded)
    failed = subprocess.run([binary, "fsa", "review", project, "--sheet", expanded, "--strict"],
                            capture_output=True, text=True)
    assert failed.returncode != 0
    report = json.loads(failed.stdout)
    assert mcp_reports(binary, project, [{"sheet": expanded}], tool_name="fsa_review") == [report]
    assert any(item["code"] == "designation_note_overlap" and item["related"] == "gauge"
               for item in report["findings"])

    edit(project, [{"action": "put_signal", "id": "crossing", "signal": {
        "from": "gauge", "to": "legacy-analyzer", "kind": "electrical",
    }}])
    edit(project, [place("gauge", [220, 30]), place("legacy-analyzer", [220, 210])], expanded)
    failed = subprocess.run([binary, "fsa", "review", project, "--sheet", expanded, "--strict"],
                            capture_output=True, text=True)
    assert failed.returncode != 0
    report = json.loads(failed.stdout)
    assert mcp_reports(binary, project, [{"sheet": expanded}], tool_name="fsa_review") == [report]
    assert any(item["code"] == "signal_through_instrument_detail" and item["related"] == "analyzer"
               and item["object"] == {"kind": "signal", "id": "crossing"} for item in report["findings"])

    before = project.read_bytes()
    invalid = {**analyzer, "designation": {"quantity": "A", "analysis": {**analysis, "range": ""}}}
    actions_path.write_text(json.dumps([{"action": "put_device", "id": "analyzer", "device": invalid}]),
                            encoding="utf-8")
    failed = subprocess.run([binary, "fsa", "edit", project, "--actions", actions_path, "--output", project],
                            capture_output=True, text=True)
    assert failed.returncode != 0 and "type, measured parameter and range" in failed.stderr
    assert project.read_bytes() == before
    (errors,) = mcp_reports(binary, None, [{"factory_base64": base64.b64encode(before).decode("ascii"),
                                           "actions": json.loads(actions_path.read_text(encoding="utf-8"))}],
                            tool_name="fsa_edit", expect_error=True)
    assert errors["code"] == -32602 and "type, measured parameter and range" in errors["message"]
    print("CLI and MCP matched overview designations, analyzer notes, PDF and notation overlaps")


def compare_regulating_valves(binary, source, work):
    sheet = "variant/spds-expanded"
    project = work / "regulating-valves.factory"
    operations = work / "regulating-valves.json"

    def edit(archive, actions, target=None):
        command = "edit-sheet" if target else "edit"
        options = ["--sheet", target] if target else []
        params = {"factory_base64": base64.b64encode(archive.read_bytes()).decode("ascii"),
                  "actions": actions}
        if target:
            params["sheet"] = target
        (remote,) = mcp_reports(binary, None, [params], tool_name="fsa_" + command.replace("-", "_"))
        operations.write_text(json.dumps(actions), encoding="utf-8")
        subprocess.run([binary, "fsa", command, archive, *options, "--actions", operations, "--output", project],
                       check=True)
        assert base64.b64decode(remote["factory_base64"]) == project.read_bytes()

    def equipment(kind):
        return {"action": "put_process_equipment", "id": "control-valve", "equipment": {
            "kind": kind, "reference": "КР1", "name": "Регулирующий клапан"}}

    edit(source, [
        equipment("angle_control_valve"),
        {"action": "put_circuit", "id": "valve-loop", "circuit": {
            "number": 92, "name": "Регулирование давления", "function": "Регулирование",
        }},
        {"action": "put_device", "id": "valve-drive", "device": {
            "circuit": "valve-loop", "position": "92A", "name": "Привод клапана", "symbol": "actuator_fail_closed",
            "placement": {"kind": "on_regulating_valve", "equipment": "control-valve"},
        }},
        {"action": "put_device", "id": "valve-controller", "device": {
            "circuit": "valve-loop", "position": "92B", "name": "Регулятор давления", "symbol": "field_instrument",
            "designation": {"quantity": "P", "functions": "C"},
        }},
        {"action": "put_signal", "id": "valve-command", "signal": {
            "from": "valve-controller", "to": "valve-drive", "kind": "pneumatic",
        }},
    ])
    overview = cli(binary, project)["sheets"][0]
    assert any(connection["from"] == {"kind": "circuit", "id": "valve-loop"}
               and connection["to"] == {"kind": "device", "id": "valve-drive"}
               for connection in overview["composition"]["connections"])
    assert any(mount["device"] == "valve-drive" and mount["kind"] == "regulating_valve"
               for mount in overview["process_mounts"])
    early_review = json.loads(subprocess.check_output([binary, "fsa", "review", project, "--sheet", "main"],
                                                     text=True))
    assert mcp_reports(binary, project, [{"sheet": "main"}], tool_name="fsa_review") == [early_review]
    assert any(item["code"] == "signal_through_instrument_detail"
               and item["object"] == {"kind": "signal", "id": "valve-command"}
               and item["related"] == "valve-drive" for item in early_review["findings"])
    edit(project, [
        {"action": "process_position", "equipment": "control-valve", "center": [240, -360]},
        {"action": "process_rotation", "equipment": "control-valve", "rotation": "r90"},
    ], sheet)
    report = cli(binary, project)
    assert mcp_reports(binary, project, [{}]) == [report]
    assert report["sheets"][0] == overview
    before = report["sheets"][1]
    valve = before["process_geometry"]["symbols"]["control-valve"]
    assert valve["ports"] == [{"side": "left", "position": [240, -382]},
                             {"side": "bottom", "position": [218, -360]}]
    [mount] = before["process_mounts"]
    assert mount["device"] == "valve-drive" and mount["kind"] == "regulating_valve"
    assert mount["equipment"] == "control-valve" and mount["stem"][1] == [272, -360]
    assert mount["center"][0] > mount["stem"][0][0] > mount["stem"][1][0]
    assert mount["center"][1] == mount["stem"][0][1] == -360
    pdf = work / "regulating-valves.pdf"
    subprocess.run([binary, "fsa", "export", project, "--sheet", sheet, "--draft", "--output", pdf],
                   check=True, stdout=subprocess.DEVNULL)
    (exported,) = mcp_reports(binary, project, [{"sheets": [sheet], "draft": True}], tool_name="fsa_export")
    assert base64.b64decode(exported["pdf_base64"]) == pdf.read_bytes()
    with ZipFile(source) as original, ZipFile(project) as edited:
        assert original.read("scene.json") == edited.read("scene.json")

    edit(project, [equipment("angle_shutoff_valve")])
    failed = subprocess.run([binary, "fsa", "review", project, "--sheet", sheet, "--strict"],
                            capture_output=True, text=True)
    assert failed.returncode != 0
    findings = json.loads(failed.stdout)
    assert mcp_reports(binary, project, [{"sheet": sheet}], tool_name="fsa_review") == [findings]
    assert any(item["code"] == "mount_target_unavailable" and item["related"] == "control-valve"
               for item in findings["findings"])
    print("CLI and MCP matched regulating valve ports, rotated actuator stem, PDF and missing mount findings")


def compare_scene_armature(binary, source, work):
    sheet_id = "variant/spds-expanded"
    project = work / "scene-armature.factory"
    operations = work / "actions.json"

    def edit(archive, actions, sheet=None):
        operation = "edit-sheet" if sheet else "edit"
        operations.write_text(json.dumps(actions), encoding="utf-8")
        command = [binary, "fsa", operation, archive, "--actions", operations, "--output", project]
        arguments = {"actions": actions, "factory_base64": base64.b64encode(archive.read_bytes()).decode("ascii")}
        if sheet:
            command += ["--sheet", sheet]
            arguments["sheet"] = sheet
        (remote,) = mcp_reports(binary, None, [arguments], tool_name="fsa_" + operation.replace("-", "_"))
        subprocess.run(command, check=True)
        assert base64.b64decode(remote["factory_base64"]) == project.read_bytes()

    physical_outlet = {"from": "steam_valve", "from_port": 0, "to": "exchanger", "to_port": 1}
    edit(source, [
        {"action": "put_process_equipment", "id": "test-vessel", "equipment": {
            "kind": "vessel", "reference": "Е-93", "name": "Резервный аппарат",
        }},
        {"action": "put_process_line", "id": "scene-branch", "line": {
            "from": {"part": "steam_valve", "direction": "outlet", "port": 0},
            "to": {"equipment": "test-vessel", "side": "bottom"},
            "kind": "pipe", "reference": "Т-93",
        }},
        {"action": "put_device", "id": "valve-instrument", "device": {
            "position": "93A", "name": "Положение клапана", "symbol": "field_instrument",
            "placement": {"kind": "on_equipment", "anchor": {"part": "steam_valve", "side": "right"}},
        }},
        {"action": "put_device", "id": "pipe-instrument", "device": {
            "position": "93B", "name": "Контроль расхода", "symbol": "field_instrument",
            "placement": {"kind": "in_communication", "anchor": {"pipe": physical_outlet}},
        }},
    ])
    baseline = cli(binary, project)
    symbol = {"kind": "angle_control_valve", "rotation": "r90", "swap_ports": True}
    edit(project, [{"action": "scene_position", "part": "steam_valve", "center": [-240, 12]},
                   {"action": "scene_armature", "part": "steam_valve", "symbol": symbol}], sheet_id)
    inspected = cli(binary, project)
    assert mcp_reports(binary, project, [{}]) == [inspected]
    assert inspected["sheets"][0] == baseline["sheets"][0]
    detail = inspected["sheets"][1]
    geometry = detail["scene_armature"]
    assert geometry["equipment"]["steam_valve"] == {
        "symbol": symbol, "inlet": [-262, 12], "outlet": [-240, -10],
    }
    physical = next(route["points"] for route in geometry["pipes"] if route["pipe"] == physical_outlet)
    assert physical[:2] == [[-240, -10], [-240, -28]]
    inlet = next(route["points"] for route in geometry["pipes"] if route["pipe"]["to"] == "steam_valve")
    assert inlet[-2:] == [[-280, 12], [-262, 12]]
    assert detail["process_geometry"]["lines"]["scene-branch"][0] == physical[0]
    assert all(a[0] == b[0] or a[1] == b[1] for a, b in zip(physical, physical[1:]))
    actual = {mount["device"]: mount for mount in detail["process_mounts"]}
    [contact, instrument_rim] = actual["valve-instrument"]["lead"]
    assert contact[0] == instrument_rim[0] and abs(instrument_rim[1] - contact[1] - 23.0) < 1e-5
    assert actual["pipe-instrument"]["pipe"] == physical_outlet
    with ZipFile(source) as original, ZipFile(project) as saved:
        assert original.read("scene.json") == saved.read("scene.json")
    pdf = work / "scene-armature.pdf"
    subprocess.run([binary, "fsa", "export", project, "--sheet", sheet_id, "--draft", "--output", pdf],
                   check=True, stdout=subprocess.DEVNULL)
    (remote_pdf,) = mcp_reports(binary, project, [{"sheets": [sheet_id], "draft": True}], tool_name="fsa_export")
    assert base64.b64decode(remote_pdf["pdf_base64"]) == pdf.read_bytes()

    edit(project, [{"action": "scene_armature", "part": "steam_valve", "symbol": None}], sheet_id)
    assert cli(binary, project) == baseline
    operations.write_text(json.dumps([{"action": "scene_armature", "part": "pump", "symbol": symbol}]),
                          encoding="utf-8")
    archive = project.read_bytes()
    invalid = subprocess.run([binary, "fsa", "edit-sheet", project, "--sheet", sheet_id, "--actions", operations,
                              "--output", project], capture_output=True, text=True)
    assert invalid.returncode != 0 and "unsupported FSA armature symbol for scene equipment pump" in invalid.stderr
    assert project.read_bytes() == archive
    print("CLI and MCP matched scene armature, port mapping, existing pipes, instrument leads and PDF")


def compare_combined_technology(binary, source, work):
    project = work / "combined.factory"
    edits = work / "combined.json"
    sheet = "variant/spds-expanded"
    basis_sheet = "variant/technology"

    def encoded(archive):
        return base64.b64encode(archive.read_bytes()).decode("ascii")

    technology = {"id": "technology", "name": "Технологическая схема", "technology": "iso_pid"}
    (remote,) = mcp_reports(binary, None, [{"factory_base64": encoded(source), **technology}], tool_name="fsa_create_sheet")
    subprocess.run([binary, "fsa", "create-sheet", source, "--id", "technology", "--name", technology["name"],
                    "--technology", "iso-pid", "--output", project], check=True)
    assert project.read_bytes() == base64.b64decode(remote["factory_base64"])

    def edit(target, actions):
        verb = "edit-sheet" if target else "edit"
        args = {"factory_base64": encoded(project), "actions": actions}
        options = ["--sheet", target] if target else []
        if target:
            args["sheet"] = target
        (remote,) = mcp_reports(binary, None, [args], tool_name="fsa_" + verb.replace("-", "_"))
        edits.write_text(json.dumps(actions), encoding="utf-8")
        subprocess.run([binary, "fsa", verb, project, *options, "--actions", edits, "--output", project], check=True)
        assert project.read_bytes() == base64.b64decode(remote["factory_base64"])

    pipe = {"from": "steam_valve", "from_port": 0, "to": "exchanger", "to_port": 1}
    positions = cli(binary, source, "--sheet", sheet)["sheets"][0]["diagram"]["nodes"]
    edit(basis_sheet, [
        *({"action": "scene_position", "part": part, "center": node["position"]}
          for part, node in positions.items() if part != "steam_valve"),
        {"action": "scene_position", "part": "steam_valve", "center": [-205, 12]},
        {"action": "scene_node", "part": "steam_valve", "label": "Клапан подачи пара", "reference": "КТ-41"},
        {"action": "scene_pipe_bend", "pipe": pipe, "bend": [-115, 12]},
        {"action": "scene_line_details", "pipe": pipe, "data": {"reference": "Т-77", "nominal_size_mm": 40}},
    ])
    edit(None, [{"action": "put_device", "id": "basis-gauge", "device": {
        "name": "Местный датчик", "position": "41", "symbol": "field_instrument",
        "placement": {"kind": "on_equipment", "anchor": {"part": "steam_valve", "side": "bottom"}},
    }}])
    edit(sheet, [{"action": "scene_position", "part": "steam_valve", "center": [-285, 12]},
                 {"action": "technology_basis", "basis": {"sheet": basis_sheet, "kind": "process_connections",
                                                          "designation": "ПАР-01-ТХ"}}])

    def inspected():
        expected = cli(binary, project, "--sheet", sheet)
        assert mcp_reports(binary, project, [{"sheet": sheet}]) == [expected]
        return expected["sheets"][0]

    linked = inspected()
    actual = linked["combined_technology"]
    assert actual["available"] and actual["drawing_kind"] == "iso_pid"
    assert actual["nodes"]["steam_valve"] == [-205, 12]
    route = next(route for route in actual["routes"] if route["pipe"] == pipe)
    assert route["bend"] == [-115, 12] and route["data"] == {"reference": "Т-77", "nominal_size_mm": 40}
    mount = next(item for item in linked["process_mounts"] if item["device"] == "basis-gauge")
    assert mount["lead"][0][0] == -205
    assert linked["diagram"]["nodes"]["steam_valve"]["position"] == [-285, 12]
    assert "combined_technology" not in cli(binary, project, "--sheet", "main")["sheets"][0]
    before = project.read_bytes()
    edits.write_text(json.dumps([{"action": "scene_position", "part": "steam_valve", "center": [0, 0]}]))
    invalid = subprocess.run([binary, "fsa", "edit-sheet", project, "--sheet", sheet,
                              "--actions", edits, "--output", project], capture_output=True, text=True)
    assert invalid.returncode != 0 and "edit the technology basis" in invalid.stderr and project.read_bytes() == before

    checks = [{"action": "manual_check", "rule": rule, "attestation": {"decision": "checked", "reviewer": "QA"}}
              for rule in ("process_representation", "instrument_notation", "signal_presentation")]
    edit(sheet, checks)
    ready = json.loads(subprocess.check_output([binary, "fsa", "review", project, "--sheet", sheet, "--require-manual-checks"]))
    assert ready["manual_checks_complete"]
    edit(basis_sheet, [{"action": "scene_position", "part": "steam_valve", "center": [-180, 22]}])
    changed = inspected()
    assert changed["combined_technology"]["nodes"]["steam_valve"] == [-180, 22]
    assert next(item for item in changed["process_mounts"] if item["device"] == "basis-gauge")["lead"][0][0] == -180
    stale = json.loads(subprocess.check_output([binary, "fsa", "review", project, "--sheet", sheet]))
    assert all(check["status"] == "stale" for check in stale["manual_checks"])
    assert mcp_reports(binary, project, [{"sheet": sheet}], tool_name="fsa_review") == [stale]
    with ZipFile(source) as original, ZipFile(project) as result:
        assert original.read("scene.json") == result.read("scene.json")

    missing = work / "basis-missing.factory"
    with ZipFile(project) as original, ZipFile(missing, "w") as draft:
        for entry in original.infolist():
            data = original.read(entry)
            if entry.filename == "automation.json":
                automation = json.loads(data)
                del automation["diagram_variants"]["technology"]
                data = json.dumps(automation).encode()
            draft.writestr(entry, data)
    deferred = subprocess.run([binary, "fsa", "review", missing, "--sheet", sheet, "--strict"], capture_output=True, text=True)
    assert deferred.returncode != 0
    assert any(issue["code"] == "technology_basis_unavailable" for issue in json.loads(deferred.stdout)["findings"])
    assert not cli(binary, missing, "--sheet", sheet)["sheets"][0]["combined_technology"]["available"]

    pdf = work / "combined.pdf"
    subprocess.run([binary, "fsa", "export", project, "--sheet", sheet, "--draft", "--output", pdf],
                   check=True, stdout=subprocess.DEVNULL)
    (remote_pdf,) = mcp_reports(binary, project, [{"sheets": [sheet], "draft": True}], tool_name="fsa_export")
    assert base64.b64decode(remote_pdf["pdf_base64"]) == pdf.read_bytes()
    edit(sheet, [{"action": "technology_basis", "basis": None}])
    detached = inspected()
    assert "combined_technology" not in detached
    assert next(item for item in detached["process_mounts"] if item["device"] == "basis-gauge")["lead"][0][0] == -285
    print("CLI and MCP matched linked technology drawings, mount coordinates, stale checks and PDF")


def structural_fixture(binary, source, work):
    target = work / "structural-source.factory"
    actions = work / "structural-actions.json"
    actions.write_text(json.dumps([
        {"action": "put_circuit", "id": "pressure", "circuit":
         {"number": 31, "name": "Давление на выходе", "function": "Автоматическое регулирование"}},
        {"action": "put_circuit", "id": "interlock", "circuit":
         {"number": 32, "name": "Контроль уровня", "function": "Разрешение работы"}},
        {"action": "put_device", "id": "pressure-sensor", "device": {
            "circuit": "pressure", "position": "31A", "name": "Датчик давления", "symbol": "field_instrument",
            "designation": {"quantity": "P", "attributes": "T"},
            "placement": {"kind": "on_equipment", "anchor": {"part": "exchanger", "side": "top"}},
        }},
        {"action": "put_device", "id": "controller", "device": {
            "circuit": "pressure", "position": "31B", "name": "Регулятор", "symbol": "digital_block",
            "designation": {"quantity": "P", "functions": "C"},
            "placement": {"kind": "cabinet", "name": "Шкаф контроллера"},
        }},
        {"action": "put_device", "id": "operator", "device": {
            "circuit": "pressure", "position": "31C", "name": "Панель оператора", "symbol": "panel_instrument",
            "designation": {"quantity": "P", "attributes": "I"},
            "placement": {"kind": "panel", "name": "Щит оператора"},
        }},
        {"action": "put_device", "id": "valve", "device": {
            "circuit": "pressure", "position": "31D", "name": "Привод клапана", "symbol": "actuator_fail_closed",
        }},
        {"action": "put_device", "id": "level", "device": {
            "circuit": "interlock", "position": "32A", "name": "Разрешение по уровню", "symbol": "field_instrument",
            "designation": {"quantity": "L", "attributes": "S"},
        }},
        *({"action": "put_signal", "id": signal, "signal": {"from": start, "to": end, "kind": kind}}
          for signal, start, end, kind in (
              ("measurement", "pressure-sensor", "controller", "intrinsically_safe_electrical"),
              ("controller-status", "controller", "operator", "system_network"),
              ("valve-command", "controller", "valve", "pneumatic"),
              ("permissive", "level", "controller", "electrical"),
          )),
    ]))
    subprocess.run([binary, "fsa", "edit", source, "--actions", actions, "--output", target], check=True)
    return target


def compare_structural_sheet(binary, source, work):
    project = structural_fixture(binary, source, work)
    archive = work / "structural.factory"
    ops = work / "layout.json"
    sheet = "variant/pressure-structure"
    encoded = lambda path: base64.b64encode(path.read_bytes()).decode("ascii")
    name = "Структура контура 31"
    subprocess.run([binary, "fsa", "create-sheet", project, "--id", "pressure-structure", "--name", name,
                    "--view", "structural", "--circuit", "pressure", "--output", archive], check=True)
    (created,) = mcp_reports(binary, None, [{"factory_base64": encoded(project), "id": "pressure-structure",
        "name": name, "view": "structural", "circuit": "pressure"}], tool_name="fsa_create_sheet")
    assert archive.read_bytes() == base64.b64decode(created["factory_base64"])

    def edit(sheet_id, actions, *, verb="edit-sheet"):
        arguments = {"factory_base64": encoded(archive), "actions": actions}
        options = []
        if sheet_id:
            arguments["sheet"] = sheet_id
            options = ["--sheet", sheet_id]
        (remote,) = mcp_reports(binary, None, [arguments], tool_name="fsa_" + verb.replace("-", "_"))
        ops.write_text(json.dumps(actions))
        subprocess.run([binary, "fsa", verb, archive, *options, "--actions", ops, "--output", archive], check=True)
        assert archive.read_bytes() == base64.b64decode(remote["factory_base64"])

    scope = cli(binary, project, "--sheet", "variant/spds-expanded")
    report = cli(binary, archive, "--sheet", sheet)
    assert report == mcp_reports(binary, archive, [{"sheet": sheet}])[0]
    details = report["sheets"][0]
    assert details["spds_view"] == "structural" and details["loop_ids"] == []
    assert details["structural_overview"] == {"id": "main", "number": 1}
    assert details["composition"]["circuits"] == ["pressure"] and not details.get("process_mounts")
    items = details["composition"]["items"]
    assert {item["item"]["id"] for item in items} == {"pressure-sensor", "controller", "operator", "valve", "permissive"}
    groups = {item["group"]["name"] for item in items if "group" in item}
    assert groups == {"Шкаф контроллера", "Щит оператора"}
    cross = next(signal for signal in details["composition"]["connections"] if signal["id"] == "permissive")
    assert cross["from"] == {"kind": "off_sheet", "id": "permissive"}

    coordinates = {"pressure-sensor": [120, 80], "valve": [680, 80],
                   "controller": [380, 245], "operator": [200, 430], "permissive": [700, 430]}
    edit(sheet, [
        *({"action": "position", "item": {"kind": "off_sheet" if key == "permissive" else "device", "id": key},
           "center": point} for key, point in coordinates.items()),
        {"action": "route", "signal": "measurement", "waypoints": [[120, 190], [380, 190]]},
        {"action": "route", "signal": "valve-command", "waypoints": [[680, 245]]},
        {"action": "route", "signal": "controller-status", "waypoints": [[315, 245], [315, 300], [200, 300]]},
        {"action": "route", "signal": "permissive", "waypoints": [[700, 310], [380, 310]]},
    ])
    assert cli(binary, archive, "--sheet", "variant/spds-expanded") == scope
    view = cli(binary, archive, "--sheet", sheet)["sheets"][0]["composition"]
    assert next(item for item in view["items"] if item["item"]["id"] == "operator")["center"] == [200, 430]

    reference = {"action": "circuit_table_reference", "circuit": {"kind": "circuit", "id": "pressure"}, "target": sheet}
    edit("main", [reference])
    table = cli(binary, archive, "--sheet", "main")["sheets"][0]["circuit_table"]
    assert next(row for row in table["rows"] if row["number"] == 31)["destination"]["id"] == sheet
    settings = {"action": "publication", "publication": {
        "format": "a3", "designation": "ACT-31", "title": name, "object": "Нагрев воды паром",
        "organization": "Проверка", "stage": "Р",
    }}
    checks = [{"action": "manual_check", "rule": rule, "attestation": {"decision": "checked", "reviewer": "QA"}}
              for rule in ("process_representation", "instrument_notation", "signal_presentation")]
    edit(sheet, [settings, *checks])
    checked = json.loads(subprocess.check_output([binary, "fsa", "review", archive, "--sheet", sheet,
                                                  "--strict", "--require-manual-checks"]))
    assert not checked["findings"] and checked["manual_checks_complete"]
    assert checked == mcp_reports(binary, archive, [{"sheet": sheet}], tool_name="fsa_review")[0]
    pdf = work / "structural.pdf"
    issued = json.loads(subprocess.check_output([binary, "fsa", "export", archive, "--sheet", sheet, "--output", pdf]))
    (remote_pdf,) = mcp_reports(binary, archive, [{"sheets": [sheet]}], tool_name="fsa_export")
    assert issued["ready"] and issued == remote_pdf["report"] and pdf.read_bytes() == base64.b64decode(remote_pdf["pdf_base64"])
    (work / "issued.factory").write_bytes(archive.read_bytes())
    paired = work / "structural-with-overview.pdf"
    subprocess.run([binary, "fsa", "export", archive, "--sheet", "main", "--sheet", sheet,
                    "--draft", "--output", paired], check=True, stdout=subprocess.DEVNULL)
    pages = re.search(rb"/Kids \[(.*?)\]", paired.read_bytes())[1]
    overview_page, structural_page = re.findall(rb"(\d+) 0 R", pages)
    links = re.findall(rb"/Subtype /Link\b(?:(?!endobj).)*?/D\s*\[\s*(\d+) 0 R /Fit\s*\]",
                       paired.read_bytes(), flags=re.S)
    assert links == [structural_page, overview_page], links
    with ZipFile(source) as before, ZipFile(archive) as after:
        assert before.read("scene.json") == after.read("scene.json")

    missing = [{"action": "delete_signal", "id": key} for key in
               ("measurement", "controller-status", "valve-command", "permissive")]
    missing += [{"action": "delete_device", "id": key} for key in coordinates if key != "permissive"]
    edit(None, missing, verb="edit")
    empty = subprocess.run([binary, "fsa", "review", archive, "--sheet", sheet, "--strict"],
                           text=True, capture_output=True)
    assert empty.returncode != 0
    assert any(item["code"] == "structural_circuit_empty" for item in json.loads(empty.stdout)["findings"])
    edit(None, [{"action": "delete_circuit", "id": "pressure"}], verb="edit")
    stale = subprocess.run([binary, "fsa", "review", archive, "--sheet", sheet, "--strict"],
                           text=True, capture_output=True)
    assert stale.returncode != 0
    stale_report = json.loads(stale.stdout)
    assert any(item["code"] == "structural_circuit_unavailable" and item["object"]["id"] == "pressure"
               for item in stale_report["findings"])
    assert all(check["status"] == "stale" for check in stale_report["manual_checks"])
    edit(sheet, [{"action": "structural_circuit", "circuit": "interlock"}])
    refreshed = cli(binary, archive, "--sheet", sheet)["sheets"][0]
    assert refreshed["composition"]["circuits"] == ["interlock"] and not refreshed["composition"]["connections"]
    assert len(refreshed["composition"]["items"]) == 1
    print("CLI and MCP matched structural sheet creation, grouping, routing, references, checking and release")


def dxf_fixture(label="SOURCE DXF T-91", tail=()):
    groups = [
        (0, "SECTION"), (2, "HEADER"), (9, "$ACADVER"), (1, "AC1027"), (0, "ENDSEC"),
        (0, "SECTION"), (2, "ENTITIES"),
        (0, "LINE"), (10, 100), (20, 500), (11, 320), (21, 500),
        (0, "LWPOLYLINE"), (90, 3), (70, 1),
        (10, 120), (20, 510), (42, 1), (10, 170), (20, 510), (10, 145), (20, 550),
        (0, "CIRCLE"), (10, 280), (20, 530), (40, 22),
        (0, "ARC"), (10, 245), (20, 580), (40, 20), (50, 315), (51, 180),
        (0, "TEXT"), (10, 120), (20, 565), (40, 7), (1, label),
        *tail, (0, "ENDSEC"), (0, "EOF"),
    ]
    return "".join(f"{code}\n{value}\n" for code, value in groups).encode("utf-8")


def dxf_block_file(blocks, entities):
    groups = [(0, "SECTION"), (2, "BLOCKS"), *blocks, (0, "ENDSEC"),
              (0, "SECTION"), (2, "ENTITIES"), *entities, (0, "ENDSEC"), (0, "EOF")]
    return "".join(f"{code}\n{value}\n" for code, value in groups).encode("utf-8")


def dxf_block_fixture():
    blocks = [
        (0, "BLOCK"), (2, "Element"), (10, 10), (20, 20),
        (0, "LINE"), (10, 10), (20, 20), (11, 14), (21, 22),
        (0, "CIRCLE"), (10, 12), (20, 22), (40, 1), (0, "ENDBLK"),
        (0, "BLOCK"), (2, "Assembly"),
        (0, "INSERT"), (2, "element"), (10, 3), (20, 5), (41, -1), (50, 90), (0, "ENDBLK"),
        (0, "BLOCK"), (2, "Label"),
        (0, "TEXT"), (10, 0), (20, 0), (40, 1), (1, "BLK"), (0, "ENDBLK"),
        (0, "BLOCK"), (2, "Unused"), (70, 4), (1, "unavailable.dwg"),
        (0, "HATCH"), (0, "ENDBLK"),
    ]
    entities = [
        (0, "INSERT"), (2, "ASSEMBLY"), (10, 100), (20, 200), (41, 2), (42, 3),
        (50, 90), (70, 2), (71, 2), (44, 20), (45, 30),
        (0, "INSERT"), (2, "label"), (10, 60), (20, 215), (41, 2), (42, 2),
    ]
    return dxf_block_file(blocks, entities)


def circuit_table_fixture(binary, source, work):
    target = work / "circuit-table.factory"
    target.write_bytes(source.read_bytes())
    actions = work / "circuit-operations.json"
    control = []
    for identifier, number, title, quantity in (
        ("pressure", 41, "Давление", "P"), ("level", 42, "Уровень", "L"),
    ):
        control.extend([
            {"action": "put_circuit", "id": identifier,
             "circuit": {"number": number, "name": title, "function": "Контроль"}},
            {"action": "put_device", "id": f"{identifier}-device", "device": {
                "circuit": identifier, "position": f"{number}A", "name": title,
                "symbol": "field_instrument", "designation": {"quantity": quantity, "attributes": "I"},
            }},
        ])
    actions.write_text(json.dumps(control))
    subprocess.run([binary, "fsa", "edit", target, "--actions", actions, "--output", target], check=True)
    for identifier, name, circuits in (("a-pressure", "Участок давления", ["pressure"]),
                                       ("b-level", "Участок уровня", ["level"]),
                                       ("spds-expanded", "", [])):
        if name:
            subprocess.run([binary, "fsa", "create-sheet", target, "--id", identifier, "--name", name,
                            "--view", "expanded", "--output", target], check=True)
        actions.write_text(json.dumps([{"action": "scope", "scope": {"circuits": circuits, "standalone": False}}]))
        subprocess.run([binary, "fsa", "edit-sheet", target, "--sheet", f"variant/{identifier}",
                        "--actions", actions, "--output", target], check=True)
    return target


def compare_circuit_table(binary, source, work):
    target = circuit_table_fixture(binary, source, work)
    operations = work / "circuit-operations.json"
    left, right = "variant/a-pressure", "variant/b-level"

    def edit(sheet, actions):
        (remote,) = mcp_reports(binary, None, [{
            "factory_base64": base64.b64encode(target.read_bytes()).decode(), "sheet": sheet, "actions": actions,
        }], tool_name="fsa_edit_sheet")
        operations.write_text(json.dumps(actions))
        subprocess.run([binary, "fsa", "edit-sheet", target, "--sheet", sheet, "--actions", operations,
                        "--output", target], check=True)
        assert target.read_bytes() == base64.b64decode(remote["factory_base64"])

    def rows():
        report = cli(binary, target, "--sheet", "main")
        assert mcp_reports(binary, target, [{"sheet": "main"}]) == [report]
        return {row["number"]: row for row in report["sheets"][0]["circuit_table"]["rows"]}

    initial = rows()
    assert initial[41]["destination"] == {"id": left, "number": 2}
    assert initial[42]["destination"] == {"id": right, "number": 3}
    assert initial[1]["circuit"] == {"kind": "legacy_loop", "id": 1}
    legacy = {"action": "circuit_table_reference", "circuit": initial[1]["circuit"], "target": right}
    edit("main", [legacy])
    assert rows()[1]["destination"]["id"] == right

    def review():
        answer = subprocess.run([binary, "fsa", "review", target, "--sheet", "main", "--strict"],
                                capture_output=True, text=True)
        report = json.loads(answer.stdout)
        assert mcp_reports(binary, target, [{"sheet": "main"}], tool_name="fsa_review") == [report]
        assert (answer.returncode != 0) == any(item["blocking"] for item in report["findings"])
        return report

    assert not review()["findings"]
    checks = [{"action": "manual_check", "rule": rule, "attestation": {"decision": "checked", "reviewer": "QA"}}
              for rule in ("process_representation", "instrument_notation", "signal_presentation")]
    sheets = ["main", left, right]
    for number, sheet in enumerate(sheets, 1):
        publication = {"action": "publication", "publication": {
            "format": "a2", "designation": f"FSA-{number}", "object": "Steam water heating",
            "title": "Automation drawings", "organization": "QA", "stage": "Р",
        }}
        edit(sheet, [publication, *checks])
    pdf = work / "circuit-table.pdf"
    published = json.loads(subprocess.check_output([binary, "fsa", "export", target,
        "--sheet", "main", "--sheet", left, "--sheet", right, "--output", pdf]))
    assert published["ready"] and not published["draft"]
    (remote_pdf,) = mcp_reports(binary, target, [{"sheets": sheets}], tool_name="fsa_export")
    assert remote_pdf["report"] == published
    assert pdf.read_bytes() == base64.b64decode(remote_pdf["pdf_base64"])
    data = pdf.read_bytes()
    kids = re.search(rb"/Kids \[(.*?)\]", data)[1]
    _, pressure_page, level_page = re.findall(rb"(\d+) 0 R", kids)
    annotations = re.findall(rb"/Subtype /Link\b(?:(?!endobj).)*?/D\s*\[\s*(\d+) 0 R /Fit\s*\]",
                             data, flags=re.S)
    assert annotations == [level_page, pressure_page, pressure_page, level_page], annotations

    pressure = {"action": "circuit_table_reference", "circuit": initial[41]["circuit"], "target": left}
    edit("main", [pressure, *checks])
    assert review()["manual_checks_complete"]
    edit(right, [{"action": "scope", "scope": {"circuits": ["level", "pressure"], "standalone": False}}])
    assert review()["manual_checks_complete"]
    edit(left, [{"action": "scope", "scope": {"circuits": [], "standalone": False}}])
    relocated = rows()
    assert relocated[41]["status"] == "invalid" and relocated[41]["candidates"] == [{"id": right, "number": 3}]
    failed = review()
    assert all(check["status"] == "stale" for check in failed["manual_checks"])
    assert {"code": "circuit_composition_sheet_invalid", "clause": "ГОСТ 21.408-2013, 5.3.7.2",
            "sheet": "main", "blocking": True, "related": left,
            "object": {"kind": "circuit_table_row", "id": initial[41]["circuit"]}} in failed["findings"]
    edit("main", [{**pressure, "target": None}])
    assert rows()[41]["destination"]["id"] == right and not review()["findings"]
    edit(right, [{"action": "scope", "scope": {"circuits": ["level"], "standalone": False}}])
    assert rows()[41]["status"] == "missing"
    assert any(item["code"] == "circuit_composition_sheet_missing" for item in review()["findings"])
    edit("main", [{"action": "circuit_table_visibility", "enabled": False}])
    assert not rows() and not review()["findings"]
    edit("main", [{"action": "circuit_table_visibility", "enabled": True}])
    assert rows()[1]["requested"] == right
    assert rows()[41]["status"] == "missing"
    subprocess.run([binary, "fsa", "create-sheet", target, "--id", "00-overview", "--name", "Additional overview",
                    "--view", "simplified", "--output", target], check=True)
    assert rows()[1]["destination"] == {"id": right, "number": 4}
    with ZipFile(source) as before, ZipFile(target) as after:
        assert before.read("scene.json") == after.read("scene.json")
    print("CLI and MCP matched scoped circuit references, stale checks, PDF destinations and table visibility")


def compare_dxf_basis(binary, source, work):
    target = work / "external.factory"
    source_dxf = work / "drawing.dxf"
    operations = work / "external.json"
    sheet = "variant/spds-expanded"
    source_dxf.write_bytes(dxf_fixture())
    payload = base64.b64encode(source_dxf.read_bytes()).decode()
    import_action = {"action": "import_dxf_basis", "filename": source_dxf.name,
                     "content_base64": payload, "designation": "01-TX",
                     "kind": "process_connections"}

    def remote_edit(path, actions):
        (result,) = mcp_reports(binary, None, [{
            "factory_base64": base64.b64encode(path.read_bytes()).decode(), "sheet": sheet, "actions": actions,
        }], tool_name="fsa_edit_sheet")
        return base64.b64decode(result["factory_base64"])

    def edited(actions):
        expected = remote_edit(target, actions)
        operations.write_text(json.dumps(actions))
        subprocess.run([binary, "fsa", "edit-sheet", target, "--sheet", sheet,
                        "--actions", operations, "--output", target], check=True)
        assert target.read_bytes() == expected

    subprocess.run([binary, "fsa", "import-dxf-basis", source, "--sheet", sheet, "--file", source_dxf,
                    "--designation", "01-TX", "--output", target], check=True)
    assert target.read_bytes() == remote_edit(source, [import_action])

    inspected = cli(binary, target, "--sheet", sheet)
    assert mcp_reports(binary, target, [{"sheet": sheet}]) == [inspected]
    dxf = inspected["sheets"][0]["external_technology"]
    assert dxf["filename"] == source_dxf.name and dxf["entities"] == 5
    assert dxf["sha256"] == hashlib.sha256(source_dxf.read_bytes()).hexdigest()
    assert dxf["source_bounds"] == [[100., 485.], [320., 600.]]
    assert dxf["drawing_bounds"][0] == [0., 0.] and dxf["drawing_bounds"][1][0] == 720.0
    assert "external_technology" not in cli(binary, target, "--sheet", "main")["sheets"][0]

    settings = dxf["settings"]
    settings["placement"] = {"origin": [-200, 40], "scale": 2.0}
    edited([{"action": "edit_dxf_basis", "settings": settings}])
    assert cli(binary, target, "--sheet", sheet)["sheets"][0]["external_technology"]["drawing_bounds"] == [
        [-200, 40], [240, 270],
    ]
    edited([{"action": "edit_dxf_basis", "settings": {**settings, "designation": ""}}])
    missing = subprocess.run([binary, "fsa", "review", target, "--sheet", sheet, "--strict"],
                             capture_output=True, text=True)
    assert missing.returncode != 0
    assert any(item["code"] == "technology_basis_designation_missing"
               for item in json.loads(missing.stdout)["findings"])
    edited([{"action": "edit_dxf_basis", "settings": settings}])
    checks = [{"action": "manual_check", "rule": rule, "attestation": {"decision": "checked", "reviewer": "QA"}}
              for rule in ("process_representation", "instrument_notation", "signal_presentation")]
    publication = {"action": "publication", "publication": {
        "format": "a2", "designation": "FSA-100", "object": "Steam water heating",
        "title": "Combined drawing", "organization": "QA", "stage": "R",
    }}
    edited([publication, *checks])
    report = subprocess.check_output([binary, "fsa", "review", target, "--sheet", sheet, "--require-manual-checks"])
    assert json.loads(report)["manual_checks_complete"]
    with ZipFile(source) as original, ZipFile(target) as updated:
        assert original.read("scene.json") == updated.read("scene.json")
    trace = [binary, "run", "--ticks", "600", "--trace-every", "10"]
    assert subprocess.check_output([*trace, source]) == subprocess.check_output([*trace, target])

    output = work / "external.pdf"
    released = json.loads(subprocess.check_output([binary, "fsa", "export", target, "--sheet", sheet,
                                                   "--output", output]))
    assert released["ready"] and not released["draft"]
    (pdf,) = mcp_reports(binary, target, [{"sheets": [sheet]}], tool_name="fsa_export")
    assert pdf["report"] == released
    assert output.read_bytes() == base64.b64decode(pdf["pdf_base64"])
    assert b"/Subtype /Image" not in output.read_bytes()

    before = target.read_bytes()
    for invalid, diagnostic in (
        (b"AutoCAD Binary DXF\x00", "binary DXF"),
        (dxf_fixture(tail=[(0, "INSERT"), (2, "PUMP"), (10, 0), (20, 0)]), "undefined DXF block"),
        (dxf_fixture(tail=[(0, "LINE"), (10, 100), (20, 20), (30, 4), (11, 110), (21, 20)]),
         "only XY model-space geometry"),
    ):
        source_dxf.write_bytes(invalid)
        rejected = subprocess.run([binary, "fsa", "import-dxf-basis", target, "--sheet", sheet, "--file", source_dxf,
                                   "--designation", "01-TX", "--output", target], capture_output=True, text=True)
        assert rejected.returncode != 0 and diagnostic in rejected.stderr and target.read_bytes() == before

    replacement = base64.b64encode(dxf_fixture("SOURCE DXF T-92")).decode()
    edited([{**import_action, "content_base64": replacement, "placement": settings["placement"]}])
    report = json.loads(subprocess.check_output([binary, "fsa", "review", target, "--sheet", sheet]))
    assert all(check["status"] == "stale" for check in report["manual_checks"])
    blocked = subprocess.run([binary, "fsa", "export", target, "--sheet", sheet,
                              "--output", work / "blocked.pdf"], capture_output=True, text=True)
    assert blocked.returncode != 0 and not (work / "blocked.pdf").exists()
    edited([{"action": "remove_dxf_basis"}])
    assert "external_technology" not in cli(binary, target, "--sheet", sheet)["sheets"][0]
    print("CLI and MCP matched DXF import, placement, replacement, stale review, vector PDF and removal")


def compare_dxf_blocks(binary, source, work):
    target = work / "dxf-blocks.factory"
    source_dxf = work / "blocks.dxf"
    source_dxf.write_bytes(dxf_block_fixture())
    sheet = "variant/spds-expanded"

    def mcp_import(project, data, *, expect_error=False):
        (result,) = mcp_reports(binary, None, [{
            "factory_base64": base64.b64encode(project.read_bytes()).decode(), "sheet": sheet,
            "actions": [{"action": "import_dxf_basis", "filename": source_dxf.name,
                         "content_base64": base64.b64encode(data).decode(), "designation": "03-TX",
                         "kind": "process_connections"}],
        }], tool_name="fsa_edit_sheet", expect_error=expect_error)
        return result

    def import_cli(project):
        return subprocess.run([binary, "fsa", "import-dxf-basis", project, "--sheet", sheet,
                               "--file", source_dxf, "--designation", "03-TX", "--output", target],
                              capture_output=True, text=True)

    imported = import_cli(source)
    assert imported.returncode == 0, imported.stderr
    saved = target.read_bytes()
    assert saved == base64.b64decode(mcp_import(source, source_dxf.read_bytes())["factory_base64"])
    desk = cli(binary, target, "--sheet", sheet)
    assert mcp_reports(binary, target, [{"sheet": sheet}]) == [desk]
    dxf = desk["sheets"][0]["external_technology"]
    assert dxf["entities"] == 9
    assert dxf["sha256"] == hashlib.sha256(source_dxf.read_bytes()).hexdigest()
    for point, expected in zip(dxf["source_bounds"], ([55, 200], [97, 226])):
        assert all(math.isclose(coordinate, value) for coordinate, value in zip(point, expected))

    drawing = work / "blocks.pdf"
    report = json.loads(subprocess.check_output([binary, "fsa", "export", target, "--sheet", sheet,
                                                 "--draft", "--output", drawing]))
    (pdf,) = mcp_reports(binary, target, [{"sheets": [sheet], "draft": True}], tool_name="fsa_export")
    assert pdf["report"] == report and drawing.read_bytes() == base64.b64decode(pdf["pdf_base64"])
    assert b"/Subtype /Image" not in drawing.read_bytes()
    if shutil.which("pdftotext"):
        assert "BLK" in subprocess.check_output(["pdftotext", drawing, "-"], text=True)

    insert = [(0, "INSERT"), (2, "part"), (10, 1), (20, 2)]
    for definition, options, diagnostic in (
        (insert, [], "cyclic DXF block reference"),
        ([(70, 4), (1, "external.dwg")], [], "external DXF block"),
        ([], [(70, 400), (71, 400)], "block instance limit"),
        ([], [(66, 1)], "INSERT attributes"),
        ([(0, "HATCH")], [], "unsupported DXF entity HATCH"),
        ([(0, "TEXT"), (1, "BLK"), (10, 0), (20, 0), (40, 1)], [(50, 45)], "rotated"),
    ):
        invalid = dxf_block_file([(0, "BLOCK"), (2, "part"), *definition, (0, "ENDBLK")],
                                 [*insert, *options])
        source_dxf.write_bytes(invalid)
        rejected = import_cli(target)
        assert rejected.returncode and diagnostic in rejected.stderr, rejected.stderr
        error = mcp_import(target, invalid, expect_error=True)
        assert error["code"] == -32602 and diagnostic in error["message"], error
        assert target.read_bytes() == saved
    print("CLI and MCP matched nested DXF arrays, mirrored geometry, PDF and rejected imports")


def compare_electrical_apparatus(binary, source, work):
    draft = work / "electrical-apparatus-draft.factory"
    ready = work / "electrical-apparatus.factory"
    overlap = work / "electrical-position-overlap.factory"
    edits = work / "electrical-actions.json"
    pdf = work / "electrical-apparatus.pdf"
    sheet = "variant/spds-expanded"

    def edit(before, after, actions, target=None):
        verb = "edit-sheet" if target else "edit"
        args = {"factory_base64": base64.b64encode(before.read_bytes()).decode("ascii"), "actions": actions}
        options = ["--sheet", target] if target else []
        if target:
            args["sheet"] = target
        edits.write_text(json.dumps(actions, ensure_ascii=False), encoding="utf-8")
        subprocess.run([binary, "fsa", verb, before, *options, "--actions", edits, "--output", after],
                       stdout=subprocess.DEVNULL, check=True)
        (remote,) = mcp_reports(binary, None, [args], tool_name="fsa_" + verb.replace("-", "_"))
        assert base64.b64decode(remote["factory_base64"]) == after.read_bytes()

    apparatus = {
        "bell": ("electric_bell", "-HA01", None, [385, 250]),
        "siren": ("electric_siren", "HL4", {"kind": "local"}, [640, 250]),
        "lamp": ("signal_lamp", "H2", {"kind": "local"}, [895, 250]),
        "board": ("light_annunciator", "=A1≠2+P2-HL03Q2", {"kind": "panel", "name": "Щит сигнализации"}, [470, 405]),
        "motor": ("electric_motor", "61C", {"kind": "panel", "name": "Щит сигнализации"}, [875, 405]),
    }

    def device(identifier, position=None):
        symbol, raw_position, placement, _ = apparatus[identifier]
        return {"action": "put_device", "id": identifier, "device": {
            "circuit": "alarm-control", "position": position or raw_position, "name": identifier,
            "symbol": symbol, "placement": placement,
        }}

    def position(identifier, center):
        return {"action": "position", "item": {"kind": "device", "id": identifier}, "center": center}

    edit(source, draft, [
        {"action": "put_circuit", "id": "alarm-control", "circuit": {
            "number": 61, "name": "Сигнализация", "function": "Сигнализация по давлению",
            "overview_designation": {"quantity": "P", "functions": "A"},
        }},
        {"action": "put_device", "id": "sensor", "device": {
            "circuit": "alarm-control", "position": "61A", "name": "Датчик", "symbol": "field_instrument",
            "designation": {"quantity": "P", "attributes": "T"},
        }},
        *(device(identifier) for identifier in apparatus),
        *({"action": "put_signal", "id": f"alarm-{receiver}", "signal": {
            "from": "sensor", "to": receiver, "kind": "electrical",
        }} for receiver in ["bell", "siren"]),
    ])
    checks = [{"action": "manual_check", "rule": rule, "attestation": {"decision": "checked", "reviewer": "QA"}}
              for rule in ("process_representation", "instrument_notation", "signal_presentation")]
    edit(draft, draft, [
        position("sensor", [260, 100]),
        *(position(identifier, fixture[3]) for identifier, fixture in apparatus.items()),
        {"action": "route", "signal": "alarm-bell", "waypoints": [[252, 150], [385, 150]]},
        {"action": "route", "signal": "alarm-siren", "waypoints": [[279, 165], [640, 165]]},
        {"action": "publication", "publication": {
            "format": "a1", "designation": "ACT-061", "object": "Учебный стенд",
            "title": "Электроаппараты ФСА", "organization": "QA", "stage": "Р",
        }},
        *checks,
    ], sheet)

    def review(archive, expected_exit, selected=sheet):
        result = subprocess.run([binary, "fsa", "review", archive, "--sheet", selected, "--strict"],
                                capture_output=True, text=True)
        assert (result.returncode != 0) == expected_exit, result.stdout
        report = json.loads(result.stdout)
        assert mcp_reports(binary, archive, [{"sheet": selected}], tool_name="fsa_review") == [report]
        return report["findings"]

    problems = review(draft, True)
    assert {(item["code"], item["object"]["id"]["id"], item.get("related")) for item in problems} == {
        ("electrical_apparatus_position", "siren", "HA2"),
        ("electrical_apparatus_position", "motor", "M1"),
    }, problems
    assert all(item["blocking"] and item["clause"] == "ГОСТ 2.710-81, 2.2.11–2.2.12" for item in problems)
    assert {item["code"] for item in review(draft, True, "main")} == {"electrical_apparatus_position"}
    denied = subprocess.run([binary, "fsa", "export", draft, "--sheet", sheet, "--output", pdf],
                            capture_output=True, text=True)
    assert denied.returncode != 0 and not pdf.exists()
    assert json.loads(denied.stdout)["review"]["findings"] == problems

    edit(draft, ready, [device("siren", "HA02"), device("motor", "M04.1Q2")])
    assert not review(ready, False)
    edit(ready, overlap, [position("siren", [435, 250])], sheet)
    assert any(item["code"] == "electrical_position_overlap" and item["object"]["id"]["id"] == "bell"
               for item in review(overlap, True))
    edit(ready, ready, checks, sheet)
    for selected in ("main", sheet):
        inspected = cli(binary, ready, "--sheet", selected)
        assert mcp_reports(binary, ready, [{"sheet": selected}]) == [inspected]
        items = {item["item"]["id"]: item for item in inspected["sheets"][0]["composition"]["items"]}
        assert all(items[identifier]["item"]["kind"] == "device" for identifier in apparatus)
        if selected == sheet:
            assert items["bell"]["group"] == {"kind": "local"}
    report = json.loads(subprocess.check_output([binary, "fsa", "export", ready, "--sheet", sheet, "--output", pdf]))
    assert report["ready"]
    (remote_pdf,) = mcp_reports(binary, ready, [{"sheets": [sheet]}], tool_name="fsa_export")
    assert base64.b64decode(remote_pdf["pdf_base64"]) == pdf.read_bytes()
    assert_printed_instrument_sizes(pdf.read_bytes(), page_count=1, expected=(12.0,))
    if pdftotext := shutil.which("pdftotext"):
        words = ElementTree.fromstring(subprocess.check_output([pdftotext, "-bbox", pdf, "-"]))
        positions = {element.text: float(element.attrib["xMin"]) for element in words.findall(".//{*}word")}
        assert all(position in positions for position in ("-HA01", "HA02", "H2", "=A1≠2+P2-HL03Q2", "M04.1Q2"))
        assert positions["M"] < positions["M04.1Q2"]
    with ZipFile(source) as original, ZipFile(ready) as saved:
        assert original.read("scene.json") == saved.read("scene.json")
    print("CLI and MCP matched electrical apparatus symbols, positions, routing checks and working PDF")


def compare_placement_groups(binary, source, work):
    draft = work / "groups-draft.factory"
    invalid = work / "groups-invalid.factory"
    ready = work / "groups-ready.factory"
    operations = work / "groups.json"
    pdf = work / "groups.pdf"
    sheet = "variant/spds-expanded"
    name = "Шкаф контроля температуры пароводяного теплообменника"

    def edit(before, after, actions, sheet_id=None):
        verb = "edit-sheet" if sheet_id else "edit"
        options = ["--sheet", sheet_id] if sheet_id else []
        arguments = {"factory_base64": base64.b64encode(before.read_bytes()).decode("ascii"), "actions": actions}
        if sheet_id:
            arguments["sheet"] = sheet_id
        operations.write_text(json.dumps(actions, ensure_ascii=False), encoding="utf-8")
        subprocess.run([binary, "fsa", verb, before, *options, "--actions", operations, "--output", after],
                       stdout=subprocess.DEVNULL, check=True)
        (remote,) = mcp_reports(binary, None, [arguments], tool_name=f"fsa_{verb.replace('-', '_')}")
        assert base64.b64decode(remote["factory_base64"]) == after.read_bytes()

    def position(identifier, center):
        return {"action": "position", "item": {"kind": "device", "id": identifier}, "center": center}

    def review(archive, expected_exit):
        result = subprocess.run([binary, "fsa", "review", archive, "--sheet", sheet, "--strict"],
                                capture_output=True, text=True)
        assert (result.returncode != 0) == expected_exit, result.stdout
        report = json.loads(result.stdout)
        assert mcp_reports(binary, archive, [{"sheet": sheet}], tool_name="fsa_review") == [report]
        return report["findings"]

    edit(source, draft, [
        {"action": "put_device", "id": identifier, "device": {
            "position": mark, "name": identifier, "symbol": symbol, "placement": placement,
            "designation": {"quantity": "T", "attributes": "I"},
        }}
        for identifier, mark, symbol, placement in [
            ("field", "101", "field_instrument", {"kind": "local"}),
            ("cabinet", "102", "panel_instrument", {"kind": "cabinet", "name": name}),
            ("panel", "103", "panel_instrument", {"kind": "panel", "name": "Пульт дистанционного управления"}),
        ]
    ])
    assert not review(draft, False)
    inspected = cli(binary, draft, "--sheet", sheet)
    assert mcp_reports(binary, draft, [{"sheet": sheet}]) == [inspected]
    local, cabinet, panel = inspected["sheets"][0]["placement_groups"]
    assert local["local"] and local["title"] == "Приборы местные"
    assert local["bounds"][1][1] < cabinet["bounds"][0][1] < panel["bounds"][0][1]
    assert cabinet["title"] == name and cabinet["bounds"][1][0] - cabinet["bounds"][0][0] > 144
    assert "placement_groups" not in cli(binary, draft, "--sheet", "main")["sheets"][0]

    checks = [{"action": "manual_check", "rule": rule, "attestation": {"decision": "checked", "reviewer": "QA"}}
              for rule in ("process_representation", "instrument_notation", "signal_presentation")]
    edit(draft, invalid, [
        position("field", [460, 390]),
        position("cabinet", [80, 110]),
        position("panel", [255, 110]),
        {"action": "publication", "publication": {
            "format": "a1", "designation": "FSA-101", "object": "Steam water heating",
            "title": "Монтажные группы", "organization": "QA", "stage": "Р",
        }},
        *checks,
    ], sheet)
    problems = review(invalid, True)
    assert {(problem["code"], problem["object"]["id"]["id"]) for problem in problems} == {
        ("local_instruments_group_order", "cabinet"),
        ("local_instruments_group_order", "panel"),
        ("placement_groups_overlap", "panel"),
    }, problems
    assert all(problem["blocking"] and problem["clause"] == "ГОСТ 21.408-2013, 5.3.6.2" for problem in problems)
    denied = subprocess.run([binary, "fsa", "export", invalid, "--sheet", sheet, "--output", pdf],
                            capture_output=True, text=True)
    assert denied.returncode != 0 and not pdf.exists()
    assert json.loads(denied.stdout)["review"]["findings"] == problems
    edit(invalid, ready, [
        position("field", [460, 110]), position("cabinet", [350, 260]), position("panel", [255, 410]), *checks,
    ], sheet)
    assert not review(ready, False)
    report = json.loads(subprocess.check_output([binary, "fsa", "export", ready, "--sheet", sheet, "--output", pdf]))
    assert report["ready"]
    (remote_pdf,) = mcp_reports(binary, ready, [{"sheets": [sheet]}], tool_name="fsa_export")
    assert base64.b64decode(remote_pdf["pdf_base64"]) == pdf.read_bytes()
    if pdftotext := shutil.which("pdftotext"):
        words = ElementTree.fromstring(subprocess.check_output([pdftotext, "-bbox", pdf, "-"]))
        by_word = {element.text: float(element.attrib["yMin"]) for element in words.findall(".//{*}word")}
        assert by_word["местные"] < by_word["Шкаф"] < by_word["Пульт"] < by_word["контроллеров"]
        assert abs(by_word["Шкаф"] - by_word["теплообменника"]) < 0.5
    with ZipFile(source) as original, ZipFile(ready) as saved:
        assert original.read("scene.json") == saved.read("scene.json")
    print("Placement group geometry, order, findings and PDF matched across CLI and MCP")


def compare_local_signal_breaks(binary, source, work):
    project = work / "signal-breaks.factory"
    edits = work / "operations.json"
    sheet = "variant/spds-expanded"

    def edit(archive, actions, target=None):
        command = "edit-sheet" if target else "edit"
        args = {"factory_base64": base64.b64encode(archive.read_bytes()).decode("ascii"), "actions": actions}
        options = ["--sheet", target] if target else []
        if target:
            args["sheet"] = target
        edits.write_text(json.dumps(actions), encoding="utf-8")
        (remote,) = mcp_reports(binary, None, [args], tool_name="fsa_" + command.replace("-", "_"))
        subprocess.run([binary, "fsa", command, archive, *options, "--actions", edits, "--output", project], check=True)
        assert project.read_bytes() == base64.b64decode(remote["factory_base64"])

    devices = {
        "source-a": ("19A", [100, 80], False), "local-a": ("19B", [520, 400], True),
        "source-z": ("19C", [330, 80], False), "local-z": ("19D", [210, 400], True),
        "blocker": ("19E", [310, 200], False),
    }
    edit(source, [
        {"action": "put_circuit", "id": "signal-test", "circuit": {
            "number": 19, "name": "Парные разрывы", "function": "Контроль",
        }},
        *({"action": "put_device", "id": id, "device": {
            "circuit": "signal-test", "position": position, "name": id,
            "symbol": "field_instrument", "placement": {"kind": "local"} if local else None,
        }} for id, (position, _, local) in devices.items()),
        *({"action": "put_signal", "id": f"signal-{letter}", "signal": {
            "from": f"source-{letter}", "to": f"local-{letter}", "kind": "electrical",
        }} for letter in ["a", "z"]),
    ])
    simple = cli(binary, project, "--sheet", "main")
    gap_a = {"departure": [100, 140], "arrival": [520, 260], "after_bends": 1}
    gap_z = {"departure": [330, 135], "arrival": [210, 260]}
    edit(project, [
        *({"action": "position", "item": {"kind": "device", "id": id}, "center": center}
          for id, (_, center, _) in devices.items()),
        {"action": "route", "signal": "signal-a", "waypoints": [[100, 115], [520, 310]]},
        {"action": "local_signal_break", "signal": "signal-a", "gap": gap_a},
        {"action": "local_signal_break", "signal": "signal-z", "gap": gap_z},
    ], sheet)

    def signals():
        inspected = cli(binary, project, "--sheet", sheet)
        assert mcp_reports(binary, project, [{"sheet": sheet}]) == [inspected]
        return {link["id"]: link for link in inspected["sheets"][0]["composition"]["connections"]}

    assert cli(binary, project, "--sheet", "main") == simple
    assert signals()["signal-z"]["break_number"] == 1
    assert signals()["signal-a"]["break_number"] == 2
    assert signals()["signal-a"]["local_break"] == gap_a

    second_gap = {"departure": [520, 285], "arrival": [605, 290], "after_bends": 1}
    edit(project, [{"action": "local_signal_breaks", "signal": "signal-a", "gaps": [gap_a, second_gap]}], sheet)
    assert signals()["signal-a"]["local_breaks"] == [{**gap_a, "number": 2}, {**second_gap, "number": 3}]
    restored_bytes = project.read_bytes()
    misordered = {**gap_a, "after_bends": 2}
    edits.write_text(json.dumps([{"action": "local_signal_breaks", "signal": "signal-a", "gaps": [misordered, second_gap]}]))
    rejected = subprocess.run([binary, "fsa", "edit-sheet", project, "--sheet", sheet, "--actions", edits,
                               "--output", project], capture_output=True, text=True)
    assert rejected.returncode != 0 and "invalid FSA local signal break positions or order" in rejected.stderr
    assert project.read_bytes() == restored_bytes

    edit(project, [{"action": "route", "signal": "signal-a", "waypoints": [[100, 115], [520, 275], [520, 310]],
                   "break_positions": [1, 2]}], sheet)
    second_gap["after_bends"] = 2
    assert signals()["signal-a"]["local_breaks"] == [{**gap_a, "number": 2}, {**second_gap, "number": 3}]

    other_sheet = "variant/breaks-return"
    subprocess.run([binary, "fsa", "create-sheet", project, "--output", project, "--id", "breaks-return",
                    "--name", "Парная схема", "--view", "expanded"], check=True)
    edit(project, [{"action": "continuation", "signal": "signal-a", "continuation": {"number": 2, "sheet": other_sheet}}], sheet)
    edit(project, [{"action": "continuation", "signal": "signal-a", "continuation": {"number": 2, "sheet": sheet}}], other_sheet)
    assert signals()["signal-a"]["local_breaks"] == [{**gap_a, "number": 3}, {**second_gap, "number": 4}]
    assert signals()["signal-a"]["continuation"] == {"number": 2, "sheet": other_sheet}

    short_gaps = [{"departure": [100, 115], "arrival": [520, 260]},
                  {"departure": [520, 280], "arrival": [520, 370]}]
    edit(project, [{"action": "route", "signal": "signal-a", "waypoints": []},
                   {"action": "local_signal_breaks", "signal": "signal-a", "gaps": short_gaps}], sheet)
    short_review = subprocess.run([binary, "fsa", "review", project, "--sheet", sheet, "--strict"], capture_output=True)
    assert short_review.returncode != 0
    assert any(finding["code"] == "continuation_segment_too_short" for finding in json.loads(short_review.stdout)["findings"])
    edit(project, [{"action": "route", "signal": "signal-a", "waypoints": [[100, 115], [520, 275], [520, 310]]},
                   {"action": "local_signal_breaks", "signal": "signal-a", "gaps": [gap_a, second_gap]}], sheet)

    overlap = {**second_gap, "departure": [522, 261]}
    edit(project, [{"action": "local_signal_breaks", "signal": "signal-a", "gaps": [gap_a, overlap]}], sheet)
    invalid = subprocess.run([binary, "fsa", "review", project, "--sheet", sheet, "--strict"], capture_output=True)
    assert invalid.returncode != 0
    assert any(finding["code"] == "signal_break_placement" and finding["related"] == "4"
               for finding in json.loads(invalid.stdout)["findings"])
    edit(project, [{"action": "local_signal_breaks", "signal": "signal-a", "gaps": [gap_a, second_gap]}], sheet)
    review = json.loads(subprocess.check_output([binary, "fsa", "review", project, "--sheet", sheet, "--strict"]))
    assert not review["findings"]  # The undrawn gap passes through an instrument.
    pdf = work / "signal-breaks.pdf"
    subprocess.run([binary, "fsa", "export", project, "--sheet", sheet, "--draft", "--output", pdf],
                   check=True, stdout=subprocess.DEVNULL)
    (remote_pdf,) = mcp_reports(binary, project, [{"sheets": [sheet], "draft": True}], tool_name="fsa_export")
    assert base64.b64decode(remote_pdf["pdf_base64"]) == pdf.read_bytes()

    edit(project, [{"action": "continuation", "signal": "signal-a", "continuation": None},
                   {"action": "local_signal_breaks", "signal": "signal-a", "gaps": [gap_a]}], sheet)

    edit(project, [{"action": "local_signal_break", "signal": "signal-z", "gap": {**gap_z, "arrival": [620, 260]}}], sheet)
    assert signals()["signal-z"]["break_number"] == 2
    assert signals()["signal-a"]["break_number"] == 1
    edit(project, [{"action": "local_signal_break", "signal": "signal-a", "gap": {**gap_a, "departure": [310, 200]}}], sheet)
    invalid = subprocess.run([binary, "fsa", "review", project, "--sheet", sheet, "--strict"], capture_output=True)
    assert invalid.returncode != 0
    findings = json.loads(invalid.stdout)["findings"]
    assert any(finding["code"] == "signal_break_placement" and finding["blocking"] for finding in findings)
    (remote,) = mcp_reports(binary, project, [{"sheet": sheet}], tool_name="fsa_review")
    assert remote == json.loads(invalid.stdout)
    edit(project, [{"action": "local_signal_break", "signal": "signal-a", "gap": None}], sheet)
    assert "local_break" not in signals()["signal-a"]
    assert signals()["signal-z"]["break_number"] == 1
    print("CLI and MCP matched multiple local signal breaks, continuations, ordering, visible route review and PDF")


def compare_working_limits(binary, source, work):
    project = work / "working-limits.factory"
    edits = work / "limits.json"
    sheet = "variant/spds-expanded"

    def edit(archive, actions):
        edits.write_text(json.dumps(actions), encoding="utf-8")
        (remote,) = mcp_reports(binary, None, [{"actions": actions,
            "factory_base64": base64.b64encode(archive.read_bytes()).decode("ascii"),
        }], tool_name="fsa_edit")
        subprocess.run([binary, "fsa", "edit", archive, "--actions", edits, "--output", project], check=True)
        assert base64.b64decode(remote["factory_base64"]) == project.read_bytes()

    sensor = {"circuit": "vacuum", "position": "17A", "name": "Датчик вакуума", "symbol": "field_instrument",
              "working_limits": {"minimum": -83, "maximum": -51, "unit": "кПа", "signal": "secondary"}}
    recorder = {"circuit": "vacuum", "position": "17C", "name": "Регистратор", "symbol": "panel_instrument",
                "working_limits": {"maximum": 61, "unit": "кПа"}}
    edit(source, [
        {"action": "put_circuit", "id": "vacuum", "circuit": {
            "number": 17, "name": "Вакуум", "function": "Контроль давления",
        }},
        *({"action": "put_device", "id": identifier, "device": device} for identifier, device in {
            "sensor": sensor,
            "indicator": {"circuit": "vacuum", "position": "17B", "name": "Индикатор", "symbol": "field_instrument"},
            "recorder": recorder,
            "local": {"position": "18", "name": "Местный термометр", "symbol": "field_instrument",
                      "placement": {"kind": "on_equipment", "anchor": {"part": "exchanger", "side": "top"}},
                      "working_limits": {"minimum": 13, "unit": "°C"}},
        }.items()),
        *({"action": "put_signal", "id": identifier, "signal": {
            "from": "sensor", "to": target, "kind": "electrical",
        }} for identifier, target in [("primary", "indicator"), ("secondary", "recorder")]),
    ])

    def inspected_limits(sheet_id):
        info = cli(binary, project, "--sheet", sheet_id)
        assert [info] == mcp_reports(binary, project, [{"sheet": sheet_id}])
        return {entry["device"]: (entry["location"]["kind"], entry["location"]["id"], entry["label"])
                for entry in info["sheets"][0]["working_limits"]}

    assert inspected_limits(sheet) == {
        "sensor": ("signal", "secondary", "−83…−51 кПа"),
        "recorder": ("signal", "secondary", "≤ 61 кПа"),
        "local": ("device", "local", "≥ 13 °C"),
    }
    assert inspected_limits("main") == {
        "sensor": ("circuit_table", "vacuum", "−83…−51 кПа"),
        "recorder": ("circuit_table", "vacuum", "≤ 61 кПа"),
        "local": ("device", "local", "≥ 13 °C"),
    }
    pdf = work / "working-limits.pdf"
    subprocess.run([binary, "fsa", "export", project, "--draft", "--output", pdf],
                   check=True, stdout=subprocess.DEVNULL)
    (remote_pdf,) = mcp_reports(binary, project, [{"draft": True}], tool_name="fsa_export")
    assert base64.b64decode(remote_pdf["pdf_base64"]) == pdf.read_bytes()

    invalid_sensor = {**sensor, "working_limits": {**sensor["working_limits"], "signal": "missing"}}
    edits.write_text(json.dumps([{"action": "put_device", "id": "sensor", "device": invalid_sensor}]), encoding="utf-8")
    original = project.read_bytes()
    invalid = subprocess.run([binary, "fsa", "edit", project, "--actions", edits, "--output", project],
                             capture_output=True, text=True)
    assert invalid.returncode != 0 and "working limits require a signal connected to device sensor" in invalid.stderr
    assert original == project.read_bytes()
    edit(project, [{"action": "delete_signal", "id": "secondary"}])
    limits = inspected_limits(sheet)
    assert limits["sensor"] == ("signal", "primary", "−83…−51 кПа")
    assert limits["recorder"] == ("device", "recorder", "≤ 61 кПа")
    print("CLI and MCP matched explicit and automatic working limit placement and PDF")


def compare_process_table(binary, source, work):
    expanded = "variant/spds-expanded"
    project = work / "process-table.factory"
    operations = work / "actions.json"

    def edit(archive, actions, sheet=None):
        verb = "edit-sheet" if sheet else "edit"
        operations.write_text(json.dumps(actions), encoding="utf-8")
        command = [binary, "fsa", verb, archive, "--actions", operations, "--output", project]
        params = {"actions": actions,
                  "factory_base64": base64.b64encode(archive.read_bytes()).decode("ascii")}
        if sheet:
            command += ["--sheet", sheet]
            params["sheet"] = sheet
        (remote,) = mcp_reports(binary, None, [params], tool_name="fsa_" + verb.replace("-", "_"))
        subprocess.run(command, check=True)
        assert base64.b64decode(remote["factory_base64"]) == project.read_bytes()

    edit(source, [
        {"action": "put_process_equipment", "id": "receiver-drawing", "equipment": {
            "kind": "vessel", "reference": "Е-5", "name": "Резервный бак",
        }},
        {"action": "put_process_line", "id": "reserve", "line": {
            "kind": "pipe", "reference": "Т7",
            "from": {"part": "water", "direction": "outlet", "port": 0},
            "to": {"equipment": "receiver-drawing", "side": "left"},
        }},
        *({"action": "put_device", "id": name, "device": {
            "position": position, "name": name, "symbol": "field_instrument",
            "placement": {"kind": "in_process_line", "line": "reserve"},
        }} for name, position in (("reserve-pressure", "55A"), ("reserve-flow", "55B"))),
    ])
    previous_main, previous_expanded = cli(binary, project)["sheets"]
    edit(project, [{"action": "process_table", "table": {"heading": "Точки ввода и контроля"}}], expanded)
    report = cli(binary, project)
    assert mcp_reports(binary, project, [{}]) == [report]
    assert report["sheets"][0] == previous_main
    detail = report["sheets"][1]
    assert "process_geometry" not in detail
    table = detail["process_table"]
    assert table["heading"] == "Точки ввода и контроля"
    assert {column["target"]["kind"] for column in table["columns"]} == {
        "scene_pipe", "scene_equipment", "drawing_line",
    }
    assert {(item["loop_id"], item["role"]) for item in table["legacy_attachments"]} == {
        (1, "measurement"), (1, "control"), (2, "measurement"),
    }
    mounts = detail["process_mounts"]
    assert len(mounts) == 2
    assert all(mount["kind"] == "table_column" and mount["column"] == {
        "kind": "drawing_line", "id": "reserve",
    } for mount in mounts)
    assert mounts[0]["lead"][0][0] != mounts[1]["lead"][0][0]
    assert mounts[0]["lead"][0][1] == mounts[1]["lead"][0][1]
    assert cli(binary, project, "--sheet", expanded) == mcp_reports(binary, project, [{"sheet": expanded}])[0]
    with ZipFile(source) as original, ZipFile(project) as changed:
        assert original.read("scene.json") == changed.read("scene.json")

    columns = [
        {"target": column["target"], "name": "Резервная вода" if column["target"]["id"] == "reserve" else column["name"]}
        for column in reversed(table["columns"])
    ]
    edit(project, [{"action": "process_table", "table": {"columns": columns}}], expanded)
    table = cli(binary, project, "--sheet", expanded)["sheets"][0]["process_table"]
    assert [column["target"] for column in table["columns"]] == [column["target"] for column in columns]
    assert table["columns"][0]["name"] == "Резервная вода"
    pdf = work / "table.pdf"
    subprocess.run([binary, "fsa", "export", project, "--sheet", expanded, "--draft", "--output", pdf],
                   check=True, stdout=subprocess.DEVNULL)
    (publication,) = mcp_reports(binary, project, [{"sheets": [expanded], "draft": True}], tool_name="fsa_export")
    assert base64.b64decode(publication["pdf_base64"]) == pdf.read_bytes()

    edit(project, [{"action": "process_table", "table": {"columns": columns[1:]}}], expanded)
    blocked = subprocess.run([binary, "fsa", "review", project, "--sheet", expanded, "--strict"],
                             capture_output=True, text=True)
    assert blocked.returncode != 0
    issues = json.loads(blocked.stdout)
    assert mcp_reports(binary, project, [{"sheet": expanded}], tool_name="fsa_review") == [issues]
    assert any(finding["code"] == "mount_table_column_unavailable"
               and finding["related"] == "drawing_line/reserve" for finding in issues["findings"])

    edit(project, [{"action": "process_table", "table": {"columns": columns, "enabled": False}}], expanded)
    graphic = cli(binary, project, "--sheet", expanded)["sheets"][0]
    assert "process_table" not in graphic
    assert graphic["process_geometry"] == previous_expanded["process_geometry"]
    assert graphic["process_mounts"] == previous_expanded["process_mounts"]
    assert graphic["diagram"]["composition_layout"]["process_table"]["columns"] == columns
    operations.write_text(json.dumps([{"action": "process_table", "table": {}}]), encoding="utf-8")
    invalid = subprocess.run([binary, "fsa", "edit-sheet", project, "--sheet", "main", "--actions", operations,
                              "--output", work / "invalid.factory"], capture_output=True, text=True)
    assert invalid.returncode != 0 and "requires an expanded sheet" in invalid.stderr
    print("CLI and MCP matched automatic and manual process tables, attachments, diagnostics and PDF")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--resaved", type=Path, action="append", default=[])
    parser.add_argument("--broken", type=Path)
    parser.add_argument("--edit", action="store_true")
    parser.add_argument("--export", action="store_true")
    args = parser.parse_args()
    binary = args.binary.resolve()
    project = Path(__file__).resolve().parents[1] / "examples/steam-water-heating.factory"
    whole = cli(binary, project)
    sheet_id = "variant/spds-expanded"
    sheet = cli(binary, project, "--sheet", sheet_id)
    loop = cli(binary, project, "--loop-id", "1")
    assert {entry["spds_view"] for entry in whole["sheets"]} == {
        "simplified",
        "expanded",
    }
    assert [entry["id"] for entry in sheet["sheets"]] == [sheet_id]
    assert sheet["sheets"][0]["loop_ids"] == [1, 2]
    assert all(not item["diagnostics"] for item in whole["loops"])
    assert loop["loops"][0]["target_tag"] == "steam_valve.opening_pct"

    assert mcp_reports(binary, project, [{}, {"sheet": sheet_id}, {"loop_id": 1}]) == [
        whole,
        sheet,
        loop,
    ]
    if args.export:
        compare_pdf_exports(binary, project)
    if args.edit:
        catalog = json.loads(subprocess.check_output([binary, "fsa", "catalog"], text=True))
        (remote_catalog,) = mcp_reports(binary, None, [{}], tool_name="fsa_catalog")
        assert catalog == remote_catalog
        assert {entry["code"] for entry in catalog["quantity_codes"]} == set(
            "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
        )
        symbols = {entry["symbol"]: entry for entry in catalog["device_symbols"]}
        assert symbols["panel_safety_device"]["outlines"] == [
            "standard", "rectangle", "diamond_in_square", "diamond_in_rectangle"
        ]
        assert symbols["actuator_fail_closed"]["manual_override"] is True
        assert catalog["safety_diamond_exception"]["forms"] == ["cabinet", "rack", "stand"]
    for archive in args.resaved:
        assert cli(binary, archive) == whole, archive

    unknown = subprocess.run(
        [binary, "fsa", "inspect", project, "--sheet", "variant/unknown"],
        capture_output=True,
        text=True,
    )
    assert unknown.returncode != 0 and "unknown automation diagram sheet" in unknown.stderr
    if args.broken:
        encoded = base64.b64encode(args.broken.read_bytes()).decode("ascii")
        (broken,) = mcp_reports(binary, None, [{"factory_base64": encoded, "loop_id": 1}])
        assert broken == cli(binary, args.broken, "--loop-id", "1")
        assert broken["loops"][0]["id"] == 1
        assert broken["loops"][0]["diagnostics"] == [
            {"code": "missing_tag", "tag": "steam_valve.opening_pct"}
        ]
    print("CLI and MCP returned matching FSA sheets, loop IDs and diagnostics")
    if args.edit:
        compare_edits(binary, project)
        print("CLI and MCP matched circuit edits, sheet layouts and review findings")
        with tempfile.TemporaryDirectory(prefix="factory-test-safety-enclosures-") as directory:
            compare_safety_enclosures(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-binary-logic-") as directory:
            compare_binary_logic(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-processing-") as directory:
            compare_signal_processing(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-auxiliary-lines-") as directory:
            compare_auxiliary_lines(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-mounts-") as directory:
            compare_process_mounts(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-technology-") as directory:
            compare_drawing_technology(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-process-table-") as directory:
            compare_process_table(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-pipeline-symbols-") as directory:
            compare_pipeline_symbols(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-fsa-machines-") as directory:
            compare_process_machines(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-regulating-valves-") as directory:
            compare_regulating_valves(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-designation-notes-") as directory:
            compare_designation_notes(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-designation-rules-") as directory:
            compare_designation_rules(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-circuit-positions-") as directory:
            compare_circuit_positions(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-scene-armature-") as directory:
            compare_scene_armature(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-fsa-working-limits-") as directory:
            compare_working_limits(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-fsa-signal-breaks-") as directory:
            compare_local_signal_breaks(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-fsa-placement-groups-") as directory:
            compare_placement_groups(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-fsa-electrical-apparatus-") as directory:
            compare_electrical_apparatus(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-fsa-combined-") as directory:
            compare_combined_technology(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-fsa-dxf-") as directory:
            compare_dxf_basis(binary, project, Path(directory))
            compare_dxf_blocks(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-fsa-circuit-table-") as directory:
            compare_circuit_table(binary, project, Path(directory))
        with tempfile.TemporaryDirectory(prefix="factory-test-fsa-structural-") as directory:
            compare_structural_sheet(binary, project, Path(directory))


if __name__ == "__main__":
    main()

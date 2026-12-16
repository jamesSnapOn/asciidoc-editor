"""Exercise the local preview service with an isolated converter stub."""

from dataclasses import replace
from concurrent.futures import ThreadPoolExecutor, TimeoutError as FutureTimeout
import http.client
import importlib.util
from datetime import datetime
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Event, Thread
import unittest
from unittest.mock import patch
from urllib.parse import unquote, urlencode, urljoin


spec = importlib.util.spec_from_file_location(
    "pdf_preview", Path(__file__).resolve().parents[1] / "tools/pdf-preview.py",
)
preview = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = preview
spec.loader.exec_module(preview)


class PreviewTests(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        directory = Path(temporary.name)
        root = directory / "project"
        chapter = root / "chapters"
        chapter.mkdir(parents=True)
        self.document = chapter / "field guide.adoc"
        self.original = "= Guide\r\n\r\nFirst résumé.\r\n"
        self.document.write_bytes(self.original.encode("utf-8"))
        self.dist = directory / "dist"
        self.dist.mkdir()
        (self.dist / "index.html").write_text("<main>Editor</main>", encoding="utf-8")
        (self.dist / "escape.adoc").symlink_to(self.document)
        converter = directory / "asciidoctor-pdf"
        converter.write_text(f"#!{sys.executable}\n" + '''
import json
from pathlib import Path
import sys
import time

source = sys.stdin.buffer.read()
if source == b"TIMEOUT":
    time.sleep(2)
if source == b"FAIL":
    print("Error: unknown theme", file=sys.stderr)
    sys.exit(1)
if source == b"WARNING":
    print("asciidoctor: WARNING: missing éclair.png", file=sys.stderr)
if source in (b"INFO", b"UNRESOLVED") and "--verbose" in sys.argv:
    print("asciidoctor: INFO: unrelated converter message", file=sys.stderr)
    if source == b"UNRESOLVED":
        print("asciidoctor: INFO: possible invalid reference: retired", file=sys.stderr)
output = Path(sys.argv[sys.argv.index("--out-file") + 1])
data = {"source": source.decode("utf-8"), "args": sys.argv[1:], "cwd": str(Path.cwd())}
output.write_bytes(b"%PDF-1.4\\n" + json.dumps(data).encode("utf-8"))
''', encoding="utf-8")
        converter.chmod(0o700)
        self.profile = preview.Profile(
            root.resolve(), self.document.resolve(), str(converter), "Field Notes", "themes", "fonts",
            attributes=("showtitle",),
        )

    def start_server(self):
        server = preview.PreviewServer(0, self.dist.resolve(), self.profile)
        thread = Thread(target=server.serve_forever, kwargs={"poll_interval": 0.01}, daemon=True)
        thread.start()
        self.addCleanup(server.server_close)
        self.addCleanup(thread.join, 2)
        self.addCleanup(server.shutdown)
        return server

    @staticmethod
    def request(server, method, path, body=None, headers=None, *, timeout=5):
        connection = http.client.HTTPConnection("127.0.0.1", server.server_port, timeout=timeout)
        try:
            connection.request(method, path, body=body, headers=headers or {})
            response = connection.getresponse()
            return response.status, response.headers, response.read()
        finally:
            connection.close()

    def test_writer_copies_are_opt_in_and_cannot_change_existing_themes(self):
        headers = {"Content-Type": "application/json"}
        request = {"base": "manual", "label": "Print edition", "values": {
            "page-columns": "2", "header-verso-left-content": "{page-number}",
            "image-border-width": "0.5", "title-page-title-font-color": "000000",
        }}
        def post(data):
            return self.request(server, "POST", preview.TEMPLATE_PATH, json.dumps(data), headers)

        server = self.start_server()
        self.assertEqual(post(request)[0], 403)
        directory = self.dist.parent / "copies"
        directory.mkdir()
        parent = self.document.parent / "base.yml"
        parent.write_bytes(b"extends: default\n")
        template = preview.Template("manual", "Manual", theme="./chapters/base.yml", writer_base="manual")
        self.profile = replace(self.profile, theme=None, themes_dir=None, templates=(template,),
                               writer_directory=directory)
        server = self.start_server()
        for change in ({"base": "../other.yml"}, {"label": "Bad\nname"}, {"label": "Manual"},
                       {"values": {}}, {"values": {"extends": "../../../root"}},
                       {"values": {"table-head-font-color": "183A63", "table-head-background-color": "183A63"}},
                       {"values": {"page-columns": 9}}, {"path": "replace.yml"}):
            self.assertEqual(post({**request, **change})[0], 400, change)
        self.assertEqual(list(directory.iterdir()), [])
        with patch.object(preview, "load_template_metadata", side_effect=lambda items, work, ruby=None: items):
            status, _, result = post(request)
        self.assertEqual(status, 201, result)
        record = json.loads(result)
        self.assertEqual(record["writer"]["values"], request["values"])
        self.assertEqual(post(request)[0], 400)
        self.assertEqual(post({**request, "label": "PRINT EDITION"})[0], 400)
        path, = directory.iterdir()
        absolute = self.profile.root / record["themesdir"] / record["theme"]
        self.assertEqual(absolute.resolve(), path.resolve())
        data = path.read_bytes()
        self.assertIn(b'extends: "base.yml"', data)
        self.assertIn(b'page-columns: 2', data)
        self.assertIn(b'image-border-width: 0.5', data)
        self.assertIn(b'title-page-title-font-color: "000000"', data)
        restored = lambda: list(preview.writer_templates.restore_copies(
            directory, self.profile.root, self.profile.templates))
        self.assertEqual(restored(), [server.profile.templates[-1]])
        path.write_bytes(data + b'extends: wrong\n')
        self.assertEqual(restored(), [])
        path.unlink()
        path.symlink_to(parent)
        self.assertEqual(restored(), [])
        with self.assertRaises(ValueError):
            preview.writer_templates.save_copy(directory, self.profile.root, self.profile.templates, **request)
        self.assertEqual(parent.read_bytes(), b"extends: default\n")

    def test_converter_uses_unsaved_bytes_and_keeps_project_context(self):
        source = b"= Draft\r\n\r\nUpdated content.\r\n"
        pdf = self.profile.render(source)
        result = json.loads(pdf.data.removeprefix(b"%PDF-1.4\n"))
        self.assertEqual(source.decode("utf-8"), result["source"])
        args = result["args"]
        self.assertEqual(args[args.index("--base-dir") + 1], str(self.profile.document.parent))
        self.assertEqual(result["cwd"], str(self.profile.root))
        self.assertIn(f"docfile={self.profile.document}", args)
        self.assertIn("docname=field guide", args)
        self.assertIn("docfilesuffix=.adoc", args)
        self.assertIn("pdf-theme=Field Notes", args)
        self.assertIn("pdf-themesdir=themes", args)
        self.assertIn("pdf-fontsdir=fonts", args)
        self.assertIn("showtitle", args)
        self.assertEqual(args[-1], "-")
        self.assertEqual(self.original.encode("utf-8"), self.document.read_bytes())
        self.assertEqual(list(self.document.parent.iterdir()), [self.document])

    def test_converter_loads_profile_extensions_in_order(self):
        libraries = ("asciidoctor-mathematical", "./extensions/local-index.rb")
        profile = replace(self.profile, libraries=libraries)
        result = json.loads(profile.render(b"= Draft").data.removeprefix(b"%PDF-1.4\n"))
        args = result["args"]
        self.assertEqual(tuple(args[index + 1] for index, value in enumerate(args) if value == "--require"),
                         libraries)
        self.assertNotEqual(profile.profile_id, self.profile.profile_id)
        self.assertNotIn("--require", self.profile.command(Path("draft.pdf")))

    def test_successful_response_includes_nonfatal_publishing_diagnostics(self):
        server = self.start_server()
        for source in ("WARNING", "UNRESOLVED", "INFO", "Quiet"):
            with self.subTest(source=source):
                status, headers, body = self.request(server, "POST", preview.API_PATH,
                    json.dumps({"source": source}), {"Content-Type": "application/json"})
                self.assertEqual(status, 200)
                self.assertEqual(headers["Content-Type"], "application/pdf")
                self.assertTrue(body.startswith(b"%PDF-"))
                diagnostic = headers.get("X-AsciiDoc-Publishing-Diagnostics")
                if source == "WARNING":
                    self.assertEqual(unquote(diagnostic), "asciidoctor: WARNING: missing éclair.png")
                elif source == "UNRESOLVED":
                    self.assertEqual(unquote(diagnostic), "asciidoctor: INFO: possible invalid reference: retired")
                else:
                    self.assertIsNone(diagnostic)

    def test_visual_diagram_service_is_enabled_only_by_a_local_profile(self):
        script = '@startuml\nparticipant "Writer" as p1\nparticipant "Reviewer" as p2\np1 --> p2 : Revised draft\n@enduml'
        body = json.dumps({"source": script})
        headers = {"Content-Type": "application/json"}
        disabled = self.start_server()
        self.assertEqual(self.request(disabled, "POST", preview.DIAGRAM_PATH, body, headers)[0], 404)

        self.profile = replace(self.profile, libraries=("asciidoctor-diagram",))
        server = self.start_server()
        self.assertTrue(json.loads(self.request(server, "GET", preview.API_PATH)[2])["diagramPreview"])
        image = "data:image/svg+xml;base64,example"
        with patch.object(preview.Profile, "render_sequence", return_value=image) as render:
            for unsafe in (script.replace("p1 -->", "p3 -->"),
                           script.replace("Revised draft", "Revised [[link]]"),
                           script.replace("@enduml", "!include extra\n@enduml")):
                self.assertEqual(self.request(server, "POST", preview.DIAGRAM_PATH,
                                              json.dumps({"source": unsafe}), headers)[0], 400)
            wrong_origin = {**headers, "Origin": "http://other.invalid"}
            self.assertEqual(self.request(server, "POST", preview.DIAGRAM_PATH, body, wrong_origin)[0], 403)
            render.assert_not_called()
            status, _, response = self.request(server, "POST", preview.DIAGRAM_PATH, body, headers)
            self.assertEqual(status, 200)
            self.assertEqual(json.loads(response), {"image": image})
            render.assert_called_once_with(script.encode())
            kinds = script.replace('participant "Writer"', 'actor "Writer"')
            typed = json.dumps({"source": kinds})
            self.assertEqual(self.request(server, "POST", preview.DIAGRAM_PATH, typed, headers)[0], 200)
            render.assert_called_with(kinds.encode())

    def test_graphviz_nested_fields_and_ports_are_scoped_to_their_nodes(self):
        source = (r'digraph {' '\n'
                  r'  n1 [label="Gauge|{Dial|{<pressure> Pressure|<units> Units}}", shape=record];' '\n'
                  r'  n2 [label="{<start>Review|Check \| \{source\} \<raw\>}", shape=Mrecord];' '\n'
                  r'  n1:pressure -> n2:start [label="Inspect"];' '\n}')
        self.assertTrue(preview.valid_graphviz_script(source.encode()))
        for invalid in (
            source.replace("n2:start", "n2:pressure"),
            source.replace("n1:pressure", "n1:other"),
            source.replace("<units>", "<pressure>"),
            source.replace("<units>", "<graph>"),
            source.replace("<units>", "<id:port>"),
            source.replace("<units>", '<port" URL="injected>'),
            source.replace("Units}}", "Units}"),
            source.replace("Units}}", "Units}}suffix"),
            source.replace("Units}}", "Units|}}"),
            source.replace("Units}}", "Units{}}}"),
            source.replace("Dial", "{" * 33 + "Dial" + "}" * 33),
            source.replace('label="Inspect"', 'URL="bad"'),
        ):
            self.assertFalse(preview.valid_graphviz_script(invalid.encode()), invalid)

    def test_graphviz_requires_a_local_engine_and_limits_preview_to_the_visual_form(self):
        source = 'digraph {\n  n1 [label="Intake"];\n  n2 [label="Review"];\n  n1 -> n2 [label="Check draft"];\n}'
        headers = {"Content-Type": "application/json"}
        request = lambda draft: self.request(server, "POST", preview.DIAGRAM_PATH,
            json.dumps({"source": draft, "kind": "graphviz"}), headers)
        self.profile = replace(self.profile, libraries=("asciidoctor-diagram",))
        server = self.start_server()
        with patch.object(preview.shutil, "which", return_value=None):
            self.assertNotIn("graphvizPreview", json.loads(self.request(server, "GET", preview.API_PATH)[2]))
            self.assertEqual(request(source)[0], 404)

        with (patch.object(preview.shutil, "which", return_value="/usr/local/bin/dot"),
              patch.object(preview.Profile, "render_diagram", return_value="data:image/svg+xml;base64,example") as render):
            self.assertTrue(json.loads(self.request(server, "GET", preview.API_PATH)[2])["graphvizPreview"])
            for unsafe in (source.replace('label="Intake"', 'image="diagram.png"'),
                           source.replace('label="Intake"', 'label=<<IMG SRC="diagram.png">>'),
                           source.replace('label="Intake"', 'label="Intake", shape=box, tooltip="Imported"'),
                           source.replace('label="Intake"', 'label="Intake", shape=custom'),
                           source.replace("digraph {", "digraph {\n  rankdir=LR;\n  rankdir=TB;"),
                           source.replace("digraph {", "digraph {\n  rankdir=up;"),
                           source.replace("n1 ->", "n3 ->"),
                           source.replace("n1 ->", "include::other.adoc[]\n  n1 ->")):
                self.assertEqual(request(unsafe)[0], 400)
            render.assert_not_called()
            status, _, response = request(source)
            self.assertEqual(status, 200)
            self.assertEqual(json.loads(response), {"image": "data:image/svg+xml;base64,example"})
            render.assert_called_once_with(source.encode(), "graphviz")
            formatted = source.replace("digraph {", "digraph {\n  rankdir=LR;")
            formatted = formatted.replace('label="Intake"', 'label="Intake", shape=diamond')
            self.assertEqual(request(formatted)[0], 200)
            render.assert_called_with(formatted.encode(), "graphviz")
            cylinder = formatted.replace("shape=diamond", "shape=cylinder")
            self.assertEqual(request(cylinder)[0], 200)
            render.assert_called_with(cylinder.encode(), "graphviz")
            painted = source.replace('label="Intake"',
                'label="Intake", shape=box, style="rounded,filled,dashed", '
                'color="#244f8f", fillcolor="#f9c74f", fontcolor="#17252e", penwidth=2.5')
            self.assertEqual(request(painted)[0], 200)
            render.assert_called_with(painted.encode(), "graphviz")
            self.assertEqual(request(painted.replace('rounded,filled,dashed', 'rounded,rounded'))[0], 400)
            self.assertEqual(request(painted.replace('#f9c74f', '#bad'))[0], 400)
            grouped = source.replace("  n1 ->", "  subgraph cluster_1 {\n"
                '    label="Review group";\n    n1;\n    n2;\n  }\n  n1 ->')
            self.assertEqual(request(grouped)[0], 200)
            render.assert_called_with(grouped.encode(), "graphviz")
            unnamed = grouped.replace('    label="Review group";\n', "")
            self.assertEqual(request(unnamed)[0], 200)
            render.assert_called_with(unnamed.encode(), "graphviz")
            nested = grouped.replace('  subgraph cluster_1 {\n', '  subgraph cluster_2 {\n').replace(
                '    n1;\n', '    subgraph cluster_1 {\n      n1;\n    }\n')
            styled = nested.replace('label="Check draft"', 'label="Check, then revise", dir=both, '
                'style=dashed, arrowhead=odiamonddot, arrowtail=ltee, arrowsize=1.5')
            self.assertEqual(request(styled)[0], 200)
            render.assert_called_with(styled.encode(), "graphviz")
            for invalid in (
                grouped.replace("cluster_1", "cluster_2"),
                grouped.replace("    n2;", "    n1;"),
                grouped.replace("    n2;", "    n3;"),
                grouped.replace("    n1;\n    n2;\n", ""),
                grouped.replace('    label="Review group";', '    URL="contents";'),
                styled.replace('    subgraph cluster_1', '    subgraph cluster_2'),
                styled.replace('      n1;', '    n1;'),
                styled.replace('arrowtail=ltee', 'arrowtail=ldot'),
                styled.replace('arrowhead=odiamonddot', 'arrowhead=normalnormalnormalnormalnormal'),
                styled.replace('style=dashed', 'style=unsupported'),
            ):
                self.assertEqual(request(invalid)[0], 400)

    def test_repeated_canvas_refreshes_share_one_equation_conversion(self):
        self.profile = replace(self.profile, libraries=("asciidoctor-mathematical",))
        headers = {"Content-Type": "application/json"}
        formula = {"source": "x", "notation": "latexmath", "layout": "inline"}

        def request(**changes):
            body = json.dumps({**formula, **changes})
            status, _, data = self.request(server, "POST", preview.MATH_PATH, body, headers)
            return status, json.loads(data).get("image")

        results = ["first", "display", "ascii", preview.PreviewError("busy"), "retry", "new server"]
        with patch.object(preview.Profile, "render_equation", side_effect=results) as render:
            server = self.start_server()
            for _ in range(3):
                self.assertEqual(request(), (200, "first"))
            render.assert_called_once_with(b"x", "latexmath", "inline")
            self.assertEqual(request(layout="display"), (200, "display"))
            self.assertEqual(request(layout="display", notation="asciimath"), (200, "ascii"))
            change = dict(layout="display", notation="asciimath", source="y")
            self.assertEqual(request(**change), (422, None))
            self.assertEqual(request(**change), (200, "retry"))
            server = self.start_server()
            self.assertEqual(request(**change), (200, "new server"))

    def test_mathematical_profile_directs_generated_images_to_preview_output(self):
        profile = replace(self.profile, libraries=("asciidoctor-mathematical",))
        output = self.dist / "render.pdf"
        command = profile.command(output)
        self.assertIn(f"imagesoutdir={output.parent}", command)
        self.assertNotIn(f"imagesoutdir={self.profile.document.parent}", command)

    def test_heading_proof_in_mathematical_profile_requires_identical_output(self):
        source = b"Measurements\r\n============\r\n\r\nRead the result.\r\n"
        proof = {"status": "ready", "line": 1, "title": "Measurements", "underline": "============"}
        profile = replace(self.profile, libraries=("asciidoctor-mathematical",))
        with patch.object(preview.subprocess, "run") as parse, patch.object(preview.Profile, "render") as render:
            parse.return_value.stdout = json.dumps(proof)
            render.side_effect = [b"a", b"b", b"a", b"a"]
            self.assertEqual(preview.prove_legacy_title(profile, source, self.document)["status"], "blocked")
            self.assertEqual(preview.prove_legacy_title(profile, source, self.document), proof)
            self.assertEqual(render.call_args.args[0], b"= Measurements\r\n\r\nRead the result.\r\n")
            custom = replace(profile, libraries=("custom-section-processor",))
            self.assertEqual(preview.prove_legacy_title(custom, source, self.document)["status"], "blocked")
            self.assertEqual(parse.call_count, 2)

    def test_converter_failures_and_timeouts_are_reported(self):
        with self.assertRaisesRegex(preview.PreviewError, "unknown theme"):
            self.profile.render(b"FAIL")
        with patch.object(preview, "PDF_RENDER_TIMEOUT", 0.1):
            with self.assertRaisesRegex(preview.PreviewError, "timed out"):
                self.profile.render(b"TIMEOUT")

    def test_two_draft_previews_finish_when_requested_together(self):
        server = self.start_server()
        first_started = Event()
        release_first = Event()
        render = preview.Profile.render

        def delayed_first(profile, source, *args):
            if source == b"First draft":
                first_started.set()
                if not release_first.wait(3):
                    raise AssertionError("The test did not release the first draft.")
            return render(profile, source, *args)

        def render_draft(source):
            return self.request(server, "POST", preview.API_PATH, json.dumps({"source": source}),
                                {"Content-Type": "application/json"})

        with patch.object(preview.Profile, "render", delayed_first), ThreadPoolExecutor(2) as pool:
            first = pool.submit(render_draft, "First draft")
            try:
                self.assertTrue(first_started.wait(2))
                second = pool.submit(render_draft, "Second draft")
                with self.assertRaises(FutureTimeout):
                    second.result(timeout=0.25)
            finally:
                release_first.set()
            for pending, expected in ((first, "First draft"), (second, "Second draft")):
                status, _, data = pending.result(timeout=3)
                self.assertEqual(status, 200)
                self.assertEqual(json.loads(data.removeprefix(b"%PDF-1.4\n"))["source"], expected)

    def test_document_timestamp_is_a_soft_default_unless_epoch_is_set(self):
        modified = 1700000000
        os.utime(self.document, (modified, modified))
        timestamp = datetime.fromtimestamp(modified).astimezone()
        offset = timestamp.strftime("%z") if timestamp.utcoffset() else "UTC"
        with patch.dict(os.environ, {"SOURCE_DATE_EPOCH": ""}):
            args = self.profile.command("out.pdf")
            self.assertIn(f"docdate={timestamp:%Y-%m-%d}@", args)
            self.assertIn(f"doctime={timestamp:%H:%M:%S} {offset}@", args)
        with patch.dict(os.environ, {"SOURCE_DATE_EPOCH": "1600000000"}):
            args = self.profile.command("out.pdf")
            self.assertFalse(any(arg.startswith(("docdate=", "doctime=")) for arg in args))

    def test_serves_editor_and_renders_same_origin_request(self):
        server = self.start_server()
        self.assertEqual(self.request(server, "GET", "/?pdf-preview")[::2], (200, b"<main>Editor</main>"))
        status, headers, body = self.request(server, "GET", preview.API_PATH)
        self.assertEqual(status, 200)
        self.assertEqual(headers["Cache-Control"], "no-store")
        self.assertEqual(json.loads(body), {
            "document": "chapters/field guide.adoc",
            "source": self.original,
            "id": self.profile.profile_id,
            "theme": "Field Notes",
            "baseUrl": "/_ade-project/chapters/",
            "projectComposition": True,
        })

        headers = {"Content-Type": "application/json", "Origin": f"http://127.0.0.1:{server.server_port}"}
        status, headers, body = self.request(server, "POST", preview.API_PATH, '{"source": "= Draft"}', headers)
        self.assertEqual(status, 200)
        self.assertEqual(headers["Content-Type"], "application/pdf")
        self.assertTrue(body.startswith(b"%PDF-"))
        self.assertEqual(self.document.read_bytes(), self.original.encode("utf-8"))

    def test_project_discovery_only_marks_the_hosted_editor(self):
        index = self.dist / "index.html"
        original = b'<!doctype html><html><head><title>Editor</title></head><body></body></html>'
        index.write_bytes(original)
        (self.dist / "other.html").write_bytes(original)
        marker = b'<meta name="asciidoc-project" content="/api/project">'
        for executable in (self.profile.executable, None):
            self.profile = replace(self.profile, executable=executable)
            server = self.start_server()
            for url in ("/", "/index.html", "/?pdf-preview"):
                with self.subTest(url=url, executable=executable):
                    status, headers, body = self.request(server, "GET", url)
                    self.assertEqual(status, 200)
                    self.assertEqual(headers["Cache-Control"], "no-store")
                    self.assertEqual(body.count(marker), 1)
                    self.assertIn(marker, body.partition(b"</head>")[0])
                    self.assertEqual(int(headers["Content-Length"]), len(body))
                    status, headers, data = self.request(server, "HEAD", url)
                    self.assertEqual((status, data), (200, b""))
                    self.assertEqual(int(headers["Content-Length"]), len(body))
            self.assertEqual(self.request(server, "GET", "/other.html")[2], original)
            self.assertEqual(index.read_bytes(), original)

    def test_project_api_advertises_the_project_and_optional_publisher(self):
        server = self.start_server()
        status, _, body = self.request(server, "GET", "/api/project")
        self.assertEqual(status, 200)
        legacy = json.loads(self.request(server, "GET", preview.API_PATH)[2])
        project = json.loads(body)
        self.assertRegex(project.pop("draftId"), r"^[0-9a-f]{64}$")
        self.assertEqual(project, {
            **legacy, "projectName": "project", "projectBrowsing": True, "pdfPreview": True,
            "assetsRoot": "/_ade-project/",
        })
        self.assertEqual(self.request(server, "GET", "/api/project",
                                      headers={"Origin": "https://example.com"})[0], 403)
        self.assertEqual(self.request(server, "GET", "/api/project?from=missing.adoc")[0], 400)

    def test_project_draft_id_tracks_the_project_and_selected_document_only(self):
        def open_document(server, query=""):
            status, _, body = self.request(server, "GET", "/api/project" + query)
            self.assertEqual(status, 200)
            return json.loads(body)

        published = open_document(self.start_server())
        self.document.write_bytes(b"= Updated guide")
        self.profile = preview.Profile(self.profile.root, self.profile.document, edit_project_files=True)
        editable = open_document(self.start_server())
        self.assertNotEqual(editable["id"], published["id"])
        self.assertEqual(editable["draftId"], published["draftId"])

        manual = self.profile.root / "manual.adoc"
        manual.write_bytes(b"= Manual")
        self.profile = replace(self.profile, document=manual)
        server = self.start_server()
        owner = open_document(server)
        selected = open_document(server, "?" + urlencode({
            "from": owner["document"], "include": published["document"],
        }))
        self.assertNotEqual(selected["draftId"], owner["draftId"])
        self.assertEqual(selected["draftId"], published["draftId"])
        self.assertEqual(selected["assetsRoot"], owner["assetsRoot"])
        self.assertNotEqual(selected["baseUrl"], owner["baseUrl"])

        other_root = self.profile.root.parent / "other" / self.profile.root.name
        other = other_root / selected["document"]
        other.parent.mkdir(parents=True)
        other.write_bytes(self.document.read_bytes())
        self.profile = replace(self.profile, root=other_root, document=other)
        self.assertNotEqual(open_document(self.start_server())["draftId"], selected["draftId"])

    def test_project_only_cli_skips_all_publishing_setup(self):
        copies = self.dist.parent / "copies"
        args = ["--project-root", str(self.profile.root), "--document", self.profile.relative_document,
                "--dist", str(self.dist), "--port", "0", "--no-pdf", "--edit-project-files",
                "--asciidoctor-pdf", "missing", "--working-directory", str(copies),
                "--writer-templates", str(copies), "--template-directory", str(copies),
                "--theme", "default", "--require", "asciidoctor-diagram"]
        with patch.object(preview, "PreviewServer") as server, patch("builtins.print") as banner, \
                patch.object(preview.shutil, "which", side_effect=AssertionError("converter lookup")), \
                patch.object(preview.subprocess, "run", side_effect=AssertionError("publishing subprocess")):
            server.return_value.__enter__.return_value.server_port = 1234
            preview.main(args)
        self.assertEqual(server.call_args.args, (
            0, self.dist.resolve(), preview.Profile(self.profile.root, self.profile.document, edit_project_files=True),
        ))
        self.assertTrue(banner.call_args.args[0].endswith("http://127.0.0.1:1234/"))
        self.assertFalse(copies.exists())

    def test_project_only_host_opens_documents_and_assets_without_publishing(self):
        self.profile = replace(self.profile, executable=None,
                               libraries=("asciidoctor-diagram", "asciidoctor-mathematical"))
        root = self.profile.root
        (root / "manual.adoc").write_bytes(b"= Manual\n")
        (root / "sample.js").write_bytes(b"example()")
        (root / "figure.png").write_bytes(b"image")
        server = self.start_server()
        with patch.object(preview.subprocess, "run") as run:
            status, _, body = self.request(server, "GET", "/api/project")
            self.assertEqual(status, 200)
            project = json.loads(body)
            draft_id = project.pop("draftId")
            self.assertEqual(project, {
                "document": self.profile.relative_document, "id": self.profile.profile_id,
                "source": self.original, "baseUrl": "/_ade-project/chapters/", "assetsRoot": "/_ade-project/",
                "projectComposition": True, "projectBrowsing": True,
                "projectName": "project", "pdfPreview": False,
            })
            query = urlencode({"from": project["document"], "include": "../manual.adoc"})
            status, _, body = self.request(server, "GET", "/api/project?" + query)
            self.assertEqual(status, 200)
            manual = json.loads(body)
            self.assertEqual(manual["source"], "= Manual\n")
            self.assertNotEqual(manual["id"], project["id"])
            self.assertNotEqual(manual["draftId"], draft_id)
            self.assertFalse(manual["pdfPreview"])
            self.assertEqual(self.request(server, "GET", manual["baseUrl"] + "figure.png")[2], b"image")
            query = urlencode({"from": manual["document"], "include": "sample.js"})
            self.assertEqual(self.request(server, "GET", "/api/project?" + query)[0], 404)
            resource = self.request(server, "GET", "/api/project-resource?" + query)[2]
            self.assertEqual(json.loads(resource), {"document": "sample.js", "source": "example()"})
            self.assertEqual(self.request(server, "PUT", preview.PROJECT_FILE_PATH)[0], 403)
            self.assertEqual(self.request(server, "GET", preview.API_PATH)[0], 404)
            for path in (preview.API_PATH, preview.LEGACY_TITLE_PATH, preview.DIAGRAM_PATH,
                         preview.MATH_PATH, preview.TEMPLATE_PATH):
                status, _, _ = self.request(server, "POST", path, '{"source":"= Manual"}',
                                            {"Content-Type": "application/json"})
                self.assertEqual(status, 404, path)
            run.assert_not_called()

    def test_project_only_host_can_opt_in_to_saving_with_revision_guards(self):
        self.profile = preview.Profile(self.profile.root, self.profile.document, edit_project_files=True)
        server = self.start_server()
        project = json.loads(self.request(server, "GET", "/api/project")[2])
        self.assertTrue(project["projectEditing"])
        self.assertFalse(project["pdfPreview"])
        headers = {"Content-Type": "application/json"}
        request = {"document": project["document"], "revision": project["revision"], "source": "= Draft"}
        self.assertEqual(self.request(server, "PUT", preview.PROJECT_FILE_PATH, json.dumps(request), headers)[0], 200)
        request["source"] = "= Stale"
        self.assertEqual(self.request(server, "PUT", preview.PROJECT_FILE_PATH, json.dumps(request), headers)[0], 409)
        self.assertEqual(self.document.read_bytes(), b"= Draft")

    def test_project_only_profile_refuses_direct_renderer_calls(self):
        project = preview.Profile(self.profile.root, self.profile.document)
        with patch.object(preview.subprocess, "run") as run:
            for operation, args in (
                (project.render, (b"= Manual",)),
                (project.render_equation, (b"a", "asciimath", "inline")),
                (project.render_sequence, (b"A -> B",)),
                (preview.prove_legacy_title, (project, b"Title\n=====", None)),
            ):
                with self.subTest(operation=operation.__name__), self.assertRaisesRegex(preview.PreviewError, "disabled"):
                    operation(*args)
            run.assert_not_called()

    def test_advertises_fixed_theme_metadata_without_adding_a_selectable_template(self):
        styles = ({"role": "service-action", "formatting": {"font_color": "146F4A"}},)
        self.profile = replace(self.profile, fixed_styles=styles, fixed_running_fields=("_manual_number",))
        status, _, body = self.request(self.start_server(), "GET", preview.API_PATH)
        self.assertEqual(status, 200)
        response = json.loads(body)
        self.assertEqual(response["styles"], list(styles))
        self.assertEqual(response["running_fields"], ["_manual_number"])
        self.assertNotIn("templates", response)

    def test_advertises_invalid_theme_diagnostic_alongside_valid_manual_page_template(self):
        templates = (
            preview.Template("invalid", "Invalid manual", "book", "invalid"),
            preview.Template("manual", "Command reference", "manpage", "default"),
        )
        catalog = [
            {"styles": [], "running_fields": [], "diagnostic": "Invalid theme at line 2"},
            {"styles": [], "running_fields": ["manual-edition"]},
        ]
        result = subprocess.CompletedProcess(args=[], returncode=0, stdout=json.dumps(catalog), stderr="")
        with patch.object(preview.subprocess, "run", return_value=result):
            templates = preview.load_template_metadata(templates, self.document.parent)
        self.profile = replace(self.profile, theme=None, themes_dir=None, templates=templates)
        status, _, body = self.request(self.start_server(), "GET", preview.API_PATH)
        self.assertEqual(status, 200)
        broken, manual = json.loads(body)["templates"]
        self.assertEqual(broken["diagnostic"], "Invalid theme at line 2")
        self.assertEqual(manual["doctype"], "manpage")
        self.assertEqual(manual["running_fields"], ["manual-edition"])
        self.assertNotIn("diagnostic", manual)

    def test_renders_temporary_content_variant_without_rewriting_source(self):
        source = '= Draft\r\n\r\nifdef::technician[]\r\nHidden steps.\r\nendif::[]\r\n\r\nifeval::["{edition}" == "service"]\r\nService plan.\r\nendif::[]\r\n'
        server = self.start_server()
        headers = {"Content-Type": "application/json"}

        def render(variant):
            return self.request(server, "POST", preview.API_PATH,
                                json.dumps({"source": source, "variant": variant}), headers)

        status, _, body = render([["technician", None], ["edition", "service"]])
        self.assertEqual(status, 200)
        result = json.loads(body.removeprefix(b"%PDF-1.4\n"))
        self.assertEqual(result["source"], source)
        self.assertIn("technician!", result["args"])
        self.assertIn("edition=service", result["args"])
        self.assertEqual(self.document.read_bytes(), self.original.encode("utf-8"))

        self.assertEqual(render([["unrelated", "value"]])[0], 400)
        self.assertEqual(render([["edition", "service@"]])[0], 400)
        self.assertEqual(render([["edition", "service"], ["edition", None]])[0], 400)

    def test_opens_and_previews_a_large_document_with_an_embedded_image(self):
        source = ("= Camera inspection\r\n\r\nimage::data:image/jpeg;base64,"
                  + "A" * (17 * 1024 * 1024) + "[Inspection photo]\r\n")
        authored = source.encode("utf-8")
        self.document.write_bytes(authored)
        server = self.start_server()

        with self.subTest(operation="open"):
            status, _, body = self.request(server, "GET", preview.API_PATH)
            self.assertEqual(status, 200)
            self.assertTrue(json.loads(body)["source"] == source)

        with self.subTest(operation="preview"):
            updated = source + "\r\nRetain this caption.\r\n"
            body = json.dumps({"source": updated, "document": "updated camera guide.adoc"})
            status, _, pdf = self.request(server, "POST", preview.API_PATH, body,
                                         {"Content-Type": "application/json"}, timeout=20)
            self.assertEqual(status, 200)
            result = json.loads(pdf.removeprefix(b"%PDF-1.4\n"))
            self.assertTrue(result["source"] == updated)
            self.assertIn("docname=updated camera guide", result["args"])
        self.assertTrue(self.document.read_bytes() == authored)

    def test_rejects_a_truncated_request_with_a_large_claimed_length(self):
        server = self.start_server()
        connection = http.client.HTTPConnection("127.0.0.1", server.server_port, timeout=5)
        self.addCleanup(connection.close)
        connection.request("POST", preview.API_PATH, body='{"source": "= Draft"}',
                           headers={"Content-Type": "application/json",
                                    "Content-Length": str(1 << 64)})
        connection.sock.shutdown(socket.SHUT_WR)
        response = connection.getresponse()
        self.assertEqual(response.status, 400)
        self.assertIn("UTF-8 source text", json.loads(response.read())["error"])

    def test_discovers_themes_and_publishes_configured_templates(self):
        themes = self.profile.root / "themes"
        themes.mkdir()
        (themes / "field-notes-theme.yml").write_text("extends: default\n", encoding="utf-8")
        (themes / "index.yaml").write_text("unrelated: data\n", encoding="utf-8")
        config = self.profile.root / "templates.json"
        book = {"id": "book", "label": "Field Manual", "doctype": "book", "theme": "default"}
        config.write_text(json.dumps([book]), encoding="utf-8")
        catalog = preview.load_templates(config, (themes,), self.document.parent)
        self.profile = replace(self.profile, theme=None, themes_dir=None, templates=catalog)

        status, _, body = self.request(self.start_server(), "GET", preview.API_PATH)
        self.assertEqual(status, 200)
        templates = json.loads(body)["templates"]
        self.assertEqual(templates[0], book)
        self.assertEqual(len(templates), 2)
        self.assertEqual(templates[1]["label"], "Field Notes")
        self.assertEqual(templates[1]["theme"], "field-notes-theme.yml")
        self.assertEqual(templates[1]["themesdir"], "../themes")

    def test_template_catalog_rejects_fixed_publish_attributes(self):
        template = preview.Template("report", "Report", "article", "report", "themes")
        with self.assertRaisesRegex(ValueError, "fixed"):
            replace(self.profile, templates=(template,))
        with self.assertRaisesRegex(ValueError, "pdf-theme"):
            replace(self.profile, theme=None, themes_dir=None, attributes=("pdf-theme=locked",),
                    templates=(template,))
        profile = replace(self.profile, theme=None, themes_dir=None,
                          attributes=("pdf-theme=default@",), templates=(template,))
        self.assertIn("pdf-theme=default@", profile.command("out.pdf"))

    def test_catalog_rejects_duplicate_ids_and_multiline_attributes(self):
        config = self.profile.root / "templates.json"
        basic = {"id": "example", "label": "Example"}
        config.write_text(json.dumps([basic, basic]), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "Duplicate template id"):
            preview.load_templates(config, (), self.profile.root)
        config.write_text(json.dumps([{**basic, "theme": "default\n= Injected Heading"}]), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "theme"):
            preview.load_templates(config, (), self.profile.root)

    def test_new_document_preview_uses_only_the_draft_filename_as_identity(self):
        server = self.start_server()
        source = "= Fresh draft\n\nContents."
        with patch.dict(os.environ, {"SOURCE_DATE_EPOCH": ""}):
            status, _, body = self.request(
                server, "POST", preview.API_PATH,
                json.dumps({"source": source, "document": "new draft.adoc"}),
                {"Content-Type": "application/json"},
            )
        self.assertEqual(status, 200)
        result = json.loads(body.removeprefix(b"%PDF-1.4\n"))
        args = result["args"]
        self.assertEqual(result["source"], source)
        self.assertIn(f"docfile={self.profile.document.parent / 'new draft.adoc'}", args)
        self.assertIn("docname=new draft", args)
        self.assertIn("docfilesuffix=.adoc", args)
        self.assertEqual(args[args.index("--base-dir") + 1], str(self.profile.document.parent))
        self.assertFalse(any(arg.startswith(("docdate=", "doctime=")) for arg in args))
        self.assertEqual(list(self.document.parent.iterdir()), [self.document])

    def test_configured_project_document_uses_the_same_revision_guards_as_an_include(self):
        owner = self.profile.relative_document
        headers = {"Content-Type": "application/json"}
        topic = self.document.parent / "sibling.adoc"
        topic.write_bytes(b"= Sibling\r\n\r\nKeep this topic.\r\n")
        self.document.chmod(0o640)

        read_only = self.start_server()
        status, _, values = self.request(read_only, "GET", preview.API_PATH)
        self.assertEqual(status, 200)
        payload = json.loads(values)
        self.assertNotIn("projectEditing", payload)
        self.assertNotIn("revision", payload)

        self.profile = replace(self.profile, edit_project_files=True)
        editor = self.start_server()
        status, _, values = self.request(editor, "GET", preview.API_PATH)
        self.assertEqual(status, 200)
        payload = json.loads(values)
        self.assertEqual(payload["document"], owner)
        self.assertEqual(payload["source"], self.original)
        self.assertTrue(payload["projectEditing"])
        initial = preview.project_revision(self.original.encode())
        self.assertEqual(payload["revision"], initial)

        def save(source, revision, server=editor):
            data = json.dumps({"document": owner, "revision": revision, "source": source})
            return self.request(server, "PUT", preview.PROJECT_FILE_PATH, data, headers)

        first = self.original.replace("First", "First draft")
        second = self.original.replace("First", "Second draft")
        self.assertEqual(save(first, initial, read_only)[0], 403)
        with ThreadPoolExecutor(max_workers=2) as pool:
            results = list(pool.map(lambda value: save(value, initial), (first, second)))
        self.assertEqual(sorted(result[0] for result in results), [200, 409])
        winner = (first, second)[next(index for index, result in enumerate(results) if result[0] == 200)]
        self.assertEqual(self.document.read_bytes(), winner.encode())
        self.assertEqual(self.document.stat().st_mode & 0o777, 0o640)
        self.assertEqual(topic.read_bytes(), b"= Sibling\r\n\r\nKeep this topic.\r\n")

        self.document.write_bytes(b"= External edit\r\n\r\nCurrent disk notes.\r\n")
        self.assertEqual(save("Unexpected rewrite.\n", preview.project_revision(winner.encode()))[0], 409)
        self.assertEqual(self.document.read_bytes(), b"= External edit\r\n\r\nCurrent disk notes.\r\n")

        self.document.rename(self.document.with_name("preserved.adoc"))
        self.document.symlink_to(topic)
        self.assertEqual(self.request(editor, "GET", preview.API_PATH)[0], 422)
        self.assertEqual(save("Unexpected rewrite.\n", preview.project_revision(winner.encode()))[0], 404)
        self.assertEqual(topic.read_bytes(), b"= Sibling\r\n\r\nKeep this topic.\r\n")

    def test_managed_include_opens_previews_and_saves_its_own_file(self):
        self.profile = replace(self.profile, edit_project_files=True)
        topic_dir = self.profile.root / "topics"
        topic_dir.mkdir()
        topic = topic_dir / "night shift.adoc"
        original = "= Night shift\r\n\r\nFollow the checklist.\r\n"
        changed = original.replace("Follow", "Read")
        topic.write_bytes(original.encode())
        topic.chmod(0o640)
        server = self.start_server()
        query = urlencode({"from": self.profile.relative_document, "include": "../topics/night shift.adoc"})
        status, _, body = self.request(server, "GET", preview.API_PATH + "?" + query)
        self.assertEqual(status, 200)
        project = json.loads(body)
        self.assertEqual(project["document"], "topics/night shift.adoc")
        self.assertEqual(project["baseUrl"], "/_ade-project/topics/")
        self.assertEqual(project["source"], original)
        self.assertTrue(project["projectEditing"])
        self.assertNotEqual(project["id"], self.profile.profile_id)
        absolute_query = urlencode({"from": self.profile.relative_document, "include": str(topic)})
        status, _, body = self.request(server, "GET", preview.API_PATH + "?" + absolute_query)
        self.assertEqual(status, 200)
        self.assertEqual(json.loads(body), project)
        headers = {"Content-Type": "application/json"}

        status, _, body = self.request(server, "POST", preview.API_PATH, json.dumps({
            "source": changed, "file": project["document"],
        }), headers)
        self.assertEqual(status, 200)
        rendered = json.loads(body.removeprefix(b"%PDF-1.4\n"))
        self.assertIn(f"docfile={topic}", rendered["args"])
        self.assertEqual(rendered["args"][rendered["args"].index("--base-dir") + 1], str(topic_dir))
        self.assertEqual(rendered["source"], changed)
        self.assertEqual(topic.read_bytes(), original.encode())

        request = {"document": project["document"], "revision": project["revision"], "source": changed}
        status, _, body = self.request(server, "PUT", "/api/project-file", json.dumps(request), headers)
        self.assertEqual(status, 200)
        self.assertNotEqual(json.loads(body)["revision"], project["revision"])
        self.assertEqual(topic.read_bytes(), changed.encode())
        self.assertEqual(topic.stat().st_mode & 0o777, 0o640)
        self.assertEqual(self.document.read_bytes(), self.original.encode())

        retried, _, retry = self.request(server, "PUT", "/api/project-file", json.dumps(request), headers)
        self.assertEqual(retried, 200)
        self.assertEqual(retry, body)
        request["source"] = "Stale edit.\n"
        self.assertEqual(self.request(server, "PUT", "/api/project-file", json.dumps(request), headers)[0], 409)
        self.assertEqual(topic.read_bytes(), changed.encode())

    def test_read_only_proofs_follow_the_selected_project_document(self):
        root = self.profile.root
        (root / "topics").mkdir()
        topic = root / "topics" / "guide.adoc"
        topic.write_bytes(b"= Saved")
        (root / "alias.adoc").symlink_to(topic)
        (root / "linked").symlink_to(topic.parent, target_is_directory=True)
        (root / "script.rb").write_bytes(b"example")
        (root / ".hidden.adoc").write_bytes(b"= Hidden")
        (root.parent / "other.adoc").write_bytes(b"= Outside")
        server = self.start_server()
        selected = "topics/guide.adoc"

        def proof(path, **context):
            payload = json.dumps({"source": "= Draft", **context})
            return self.request(server, "POST", path, payload, {"Content-Type": "application/json"})

        status, _, body = proof(preview.API_PATH, projectDocument=selected)
        self.assertEqual(status, 200)
        rendered = json.loads(body.removeprefix(b"%PDF-1.4\n"))
        self.assertEqual(rendered["source"], "= Draft")
        self.assertIn(f"docfile={topic}", rendered["args"])
        self.assertEqual(rendered["args"][rendered["args"].index("--base-dir") + 1], str(topic.parent))
        with patch.object(preview, "prove_legacy_title", return_value={"status": "none"}) as check:
            status, _, _ = proof(preview.LEGACY_TITLE_PATH, projectDocument=selected, scope="headings")
            self.assertEqual(status, 200)
            check.assert_called_once_with(replace(self.profile, document=topic), b"= Draft", None, sections=True)
        for path in (preview.API_PATH, preview.LEGACY_TITLE_PATH):
            self.assertEqual(proof(path, file=selected)[0], 403)
            self.assertEqual(proof(path, projectDocument=selected, file=selected)[0], 400)
            self.assertEqual(proof(path, projectDocument=selected, document="../other.adoc")[0], 400)
            for invalid in ("alias.adoc", "linked/guide.adoc", ".hidden.adoc", "script.rb",
                            "../other.adoc", str(topic), "missing.adoc", "", None):
                with self.subTest(path=path, invalid=invalid):
                    self.assertEqual(proof(path, projectDocument=invalid)[0], 404)
        self.assertEqual(topic.read_bytes(), b"= Saved")
        self.assertEqual(self.document.read_bytes(), self.original.encode())

    def test_project_catalog_lists_only_regular_supported_files_and_contained_folders(self):
        root = self.profile.root
        topics = root / "topics"
        topics.mkdir()
        selected = topics / "Pump setup.adoc"
        selected.write_text("= Pump setup\n", encoding="utf-8")
        (topics / "unrelated.png").write_bytes(b"not an AsciiDoc topic")
        (topics / "snippet.js").write_bytes(b"example()")
        (topics / ".incomplete.adoc").write_text("= Hidden\n", encoding="utf-8")
        outside = root.parent / "outside"
        outside.mkdir()
        (outside / "external.adoc").write_text("= External\n", encoding="utf-8")
        (topics / "external.adoc").symlink_to(outside / "external.adoc")
        (topics / "external-folder").symlink_to(outside, target_is_directory=True)
        owner = self.profile.relative_document

        def endpoint(folder, source=owner):
            return "/api/project-files?" + urlencode({"from": source, "folder": folder})

        disabled = self.start_server()
        self.assertEqual(self.request(disabled, "GET", endpoint(""))[0], 403)
        self.assertEqual(self.request(disabled, "GET", endpoint("") + "&resources=true")[0], 403)
        picker = endpoint("topics") + "&documents=true"
        self.assertEqual(self.request(disabled, "GET", picker, headers={"Origin": "https://example.com"})[0], 403)
        self.assertEqual(self.request(disabled, "GET", picker + "&resources=true")[0], 400)
        self.assertEqual(self.request(disabled, "GET", endpoint("") + "&documents=false")[0], 400)
        self.assertEqual(self.request(disabled, "GET", endpoint("../outside") + "&documents=true")[0], 404)
        self.assertEqual(self.request(disabled, "GET", endpoint("", "missing.adoc") + "&documents=true")[0], 404)
        self.profile = replace(self.profile, edit_project_files=True)
        server = self.start_server()
        code, _, payload = self.request(server, "GET", endpoint(""))
        self.assertEqual(code, 200)
        self.assertEqual(json.loads(payload), {
            "entries": [{"name": "chapters", "path": "chapters"}, {"name": "topics", "path": "topics"}]
        })
        code, _, payload = self.request(server, "GET", endpoint("topics"))
        self.assertEqual(code, 200)
        self.assertEqual(self.request(disabled, "GET", picker)[::2], (code, payload))
        self.assertEqual(json.loads(payload), {"entries": [{
            "name": "Pump setup.adoc", "path": "topics/Pump setup.adoc", "target": "../topics/Pump setup.adoc",
        }]})
        for folder in ("../outside", "topics/external-folder", "topics/.cache"):
            self.assertEqual(self.request(server, "GET", endpoint(folder))[0], 404)
        self.assertEqual(self.request(server, "GET", endpoint("topics", "missing.adoc"))[0], 404)
        self.assertEqual(self.request(server, "GET", endpoint("topics"), headers={"Origin": "https://example.com"})[0], 403)
        self.assertEqual(selected.read_text(encoding="utf-8"), "= Pump setup\n")

    def test_project_catalog_lists_publisher_image_formats_for_an_owning_document(self):
        root = self.profile.root
        artwork = root / "Project artwork"
        artwork.mkdir()
        (artwork / "Diagrams").mkdir()
        (artwork / "Unsafe[folder]").mkdir()
        supported = ["1 Dial.PNG", "2 Pump.jPeG", "3 Valve.JPG", "4 Fixture.SvG"]
        for name in supported + ["Field cover.PDF", "notes.adoc", "control.py", "cover.GIF", "opaque.png.bak",
                                 ".hiding.png", "template{alpha}.png", "parts[1].jpg",
                                 "outline#front.svg", "spacing%20.jpeg"]:
            (artwork / name).write_bytes(b"Content is not read for the catalog.\n")
        external = root.parent / "outside.png"
        external.write_bytes(b"Outside the project.\n")
        (artwork / "external.png").symlink_to(external)
        (artwork / "local-link.png").symlink_to(artwork / supported[0])
        (artwork / "shortcut").symlink_to(artwork / "Diagrams", target_is_directory=True)
        owner = self.profile.relative_document

        def endpoint(folder, source=owner, **settings):
            return "/api/project-files?" + urlencode({"from": source, "folder": folder, **settings})

        server = self.start_server()
        images = endpoint("Project artwork", images="true")
        status, _, values = self.request(server, "GET", images)
        self.assertEqual(status, 200)
        self.assertEqual(json.loads(values), {"entries": [
            {"name": "Diagrams", "path": "Project artwork/Diagrams"},
            *({"name": name, "path": f"Project artwork/{name}", "target": f"../Project artwork/{name}"}
              for name in supported),
        ]})
        self.assertEqual(self.request(server, "GET", endpoint("Project artwork"))[0], 403)
        self.assertEqual(self.request(server, "GET", endpoint("Project artwork", resources="true"))[0], 403)
        self.assertEqual(self.request(server, "GET", endpoint("Project artwork", images="false"))[0], 400)
        self.assertEqual(self.request(server, "GET", endpoint("Project artwork", images="true", resources="true"))[0], 400)
        covers = endpoint("Project artwork", artwork="true")
        status, _, values = self.request(server, "GET", covers)
        self.assertEqual(status, 200)
        self.assertEqual([entry["target"] for entry in json.loads(values)["entries"] if "target" in entry],
                         [f"../Project artwork/{name}" for name in supported + ["Field cover.PDF"]])
        self.assertEqual(self.request(server, "GET", covers, headers={"Origin": "https://example.com"})[0], 403)
        self.assertEqual(self.request(server, "GET", endpoint("Project artwork", artwork="false"))[0], 400)
        self.assertEqual(self.request(server, "GET", endpoint("Project artwork", artwork="true", images="true"))[0], 400)
        self.assertEqual(self.request(server, "GET", endpoint("Project artwork/Unsafe[folder]", images="true"))[0], 404)
        self.assertEqual(self.request(server, "GET", endpoint("Project artwork/shortcut", images="true"))[0], 404)
        self.assertEqual(self.request(server, "GET", endpoint("Project artwork", "missing.adoc", images="true"))[0], 404)
        self.assertEqual(self.request(server, "GET", images, headers={"Origin": "https://example.com"})[0], 403)

    def test_project_catalog_lists_local_audio_and_video_in_read_only_profiles(self):
        root = self.profile.root
        media = root / "Project media"
        media.mkdir()
        (media / "Recordings").mkdir()
        (media / "Unsafe#folder").mkdir()
        audio = ["1 Instructions.MP3", "2 Pump.WaV", "3 Recording.WEBA", "4 Reading.OGA"]
        video = ["5 Demonstration.OGV", "6 Walkthrough.MP4"]
        shared = ["7 Recording.OGG", "8 Assembly.webm"]
        image, cover, document, source = "Equipment.SVG", "Cover.PDF", "Steps.adoc", "Collect.py"
        for name in audio + video + shared + [image, cover, "unsafe[cut].mp4", "unsafe%20.oga", ".hidden.mp3"]:
            (media / name).write_bytes(b"Content is not read for the catalog.\xff\n")
        (media / document).write_text("= Steps\n", encoding="utf-8")
        (media / source).write_text("print('test')\n", encoding="utf-8")
        outside = root.parent / "outside.mp4"
        outside.write_bytes(b"Outside the project.\n")
        (media / "alias.mp4").symlink_to(outside)
        (media / "shortcut").symlink_to(media / "Recordings", target_is_directory=True)
        owner = self.profile.relative_document

        def endpoint(folder="Project media", source_document=owner, **settings):
            return "/api/project-files?" + urlencode({"from": source_document, "folder": folder, **settings})

        def assert_catalog(server, expected, **settings):
            status, _, values = self.request(server, "GET", endpoint(**settings))
            self.assertEqual(status, 200)
            self.assertEqual(json.loads(values), {"entries": [
                {"name": "Recordings", "path": "Project media/Recordings"},
                *([{"name": "Unsafe#folder", "path": "Project media/Unsafe#folder"}]
                  if "media" not in settings and "images" not in settings and "artwork" not in settings else []),
                *({"name": name, "path": f"Project media/{name}", "target": f"../Project media/{name}"}
                  for name in expected),
            ]})

        read_only = self.start_server()
        assert_catalog(read_only, audio + shared, media="audio")
        assert_catalog(read_only, video + shared, media="video")
        assert_catalog(read_only, [image], images="true")
        assert_catalog(read_only, [cover, image], artwork="true")
        self.assertEqual(self.request(read_only, "GET", endpoint())[0], 403)
        self.assertEqual(self.request(read_only, "GET", endpoint(resources="true"))[0], 403)
        self.assertEqual(self.request(read_only, "GET", endpoint(media="text"))[0], 400)
        self.assertEqual(self.request(read_only, "GET", endpoint(media="video", artwork="true"))[0], 400)
        for folder in ("../outside", "Project media/Unsafe#folder", "Project media/shortcut"):
            self.assertEqual(self.request(read_only, "GET", endpoint(folder=folder, media="video"))[0], 404)
        self.assertEqual(self.request(read_only, "GET", endpoint(source_document="missing.adoc", media="audio"))[0], 404)
        self.assertEqual(self.request(read_only, "GET", endpoint(media="audio"), headers={"Origin": "https://example.com"})[0], 403)

        self.profile = replace(self.profile, edit_project_files=True)
        editor = self.start_server()
        assert_catalog(editor, [document])
        assert_catalog(editor, [source, document], resources="true")

    def test_include_catalog_reads_program_sources_without_opening_them_as_drafts(self):
        root = self.profile.root
        snippets = root / "snippets"
        snippets.mkdir()
        program = snippets / "pump.rs"
        source = b"// tag::configure[]\r\nconst RATE: u8 = 12;\r\n// end::configure[]\r\n"
        program.write_bytes(source)
        (snippets / "Makefile").write_bytes(b"inspect:\n\techo ready\n")
        (snippets / "opaque.data").write_bytes(b"some\x00binary")
        (snippets / "cover.png").write_bytes(b"unrelated image fixture")
        (snippets / ".local.conf").write_bytes(b"ignored hidden file\n")
        outside = root.parent / "outside.rs"
        outside.write_bytes(source)
        (snippets / "external.rs").symlink_to(outside)
        owner = self.profile.relative_document

        def catalog(resources=False):
            query = {"from": owner, "folder": "snippets"}
            if resources:
                query["resources"] = "true"
            return "/api/project-files?" + urlencode(query)

        def resource(target, source_document=owner):
            return "/api/project-resource?" + urlencode({"from": source_document, "include": target})

        self.profile = replace(self.profile, edit_project_files=True)
        server = self.start_server()
        self.assertEqual(json.loads(self.request(server, "GET", catalog())[2]), {"entries": []})
        status, _, listed = self.request(server, "GET", catalog(True))
        self.assertEqual(status, 200)
        self.assertEqual([entry["name"] for entry in json.loads(listed)["entries"]], ["Makefile", "pump.rs"])
        status, _, loaded = self.request(server, "GET", resource("../snippets/pump.rs"))
        self.assertEqual(status, 200)
        self.assertEqual(json.loads(loaded), {"document": "snippets/pump.rs", "source": source.decode()})
        self.assertEqual(self.request(server, "GET", resource("../snippets/Makefile"))[0], 200)
        self.assertEqual(self.request(server, "GET", resource("../snippets/opaque.data"))[0], 422)
        for path in ("../snippets/external.rs", "../snippets/.local.conf", "../../outside.rs"):
            self.assertEqual(self.request(server, "GET", resource(path))[0], 404)
        self.assertEqual(self.request(server, "GET", resource("../snippets/pump.rs", "missing.adoc"))[0], 404)
        self.assertEqual(self.request(server, "GET", resource("../snippets/pump.rs"),
                                      headers={"Origin": "https://example.com"})[0], 403)
        as_draft = preview.API_PATH + "?" + urlencode({"from": owner, "include": "../snippets/pump.rs"})
        self.assertEqual(self.request(server, "GET", as_draft)[0], 404)
        write = json.dumps({"document": "snippets/pump.rs", "revision": preview.project_revision(source), "source": "Oops."})
        self.assertGreaterEqual(self.request(server, "PUT", "/api/project-file", write,
                                             {"Content-Type": "application/json"})[0], 400)
        self.assertEqual(program.read_bytes(), source)

    def test_manage_files_requires_project_mode_and_existing_owned_paths(self):
        topic = self.document.parent / "topic.adoc"
        topic.write_text("= Topic\n", encoding="utf-8")
        headers = {"Content-Type": "application/json"}
        body = json.dumps({"document": "chapters/topic.adoc", "source": "= Changed\n", "revision": "0" * 64})
        query = urlencode({"from": self.profile.relative_document, "include": "topic.adoc"})
        unconfigured = self.start_server()
        status, _, response = self.request(unconfigured, "GET", preview.API_PATH + "?" + query)
        self.assertEqual(status, 200)
        included = json.loads(response)
        self.assertEqual(included["source"], "= Topic\n")
        self.assertTrue(included["projectComposition"])
        self.assertNotIn("projectEditing", included)
        self.assertNotIn("revision", included)
        self.assertEqual(self.request(unconfigured, "GET", preview.API_PATH + "?" + query, headers={
            "Origin": "http://example.test",
        })[0], 403)
        self.assertEqual(self.request(unconfigured, "PUT", "/api/project-file", body, headers)[0], 403)

        self.profile = replace(self.profile, edit_project_files=True)
        hidden = self.profile.root / ".hidden"
        hidden.mkdir()
        (hidden / "entry.adoc").write_text("= Hidden\n", encoding="utf-8")
        outside = self.profile.root.parent / "external.adoc"
        outside.write_text("= External\n", encoding="utf-8")
        (self.document.parent / "alias.adoc").symlink_to(outside)
        (self.document.parent / "notes.md").write_text("# Notes\n", encoding="utf-8")
        server = self.start_server()
        self.assertEqual(self.request(server, "GET", preview.API_PATH + "?" + query, headers={
            "Origin": "http://example.test",
        })[0], 403)
        self.assertEqual(self.request(server, "PUT", "/api/project-file", body, {
            **headers, "Origin": "http://example.test",
        })[0], 403)
        for target in (str(outside), "../../external.adoc", "notes.md", "alias.adoc", "missing.adoc",
                       "../.hidden/entry.adoc", "https://example.test/entry.adoc"):
            with self.subTest(target=target):
                query = urlencode({"from": self.profile.relative_document, "include": target})
                self.assertEqual(self.request(unconfigured, "GET", preview.API_PATH + "?" + query)[0], 404)
                self.assertEqual(self.request(server, "GET", preview.API_PATH + "?" + query)[0], 404)
        for document in (str(outside), "../external.adoc", "chapters/alias.adoc", "chapters/new.adoc"):
            with self.subTest(document=document):
                request = {"document": document, "revision": "0" * 64, "source": "= Changed\n"}
                self.assertEqual(self.request(server, "PUT", "/api/project-file", json.dumps(request), headers)[0], 404)
        self.assertEqual(outside.read_text(), "= External\n")
        self.assertEqual(topic.read_text(), "= Topic\n")

    def test_rejects_non_local_requests_and_static_root_escapes(self):
        server = self.start_server()
        for headers in ({"Host": "example.test"}, {"Origin": "http://example.test"},
                        {"Sec-Fetch-Site": "same-site"}):
            with self.subTest(headers=headers):
                status, _, _ = self.request(server, "GET", preview.API_PATH, headers=headers)
                self.assertEqual(status, 403)
        self.assertEqual(self.request(server, "GET", "/escape.adoc")[0], 404)

    def test_serves_project_images_from_the_document_base_url(self):
        chapters = self.document.parent.rename(self.profile.root / "field notes")
        self.profile = replace(self.profile, document=chapters / self.document.name)
        images = self.profile.root / "project images"
        images.mkdir()
        svg = b'<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>'
        (images / "scale drawing.svg").write_bytes(svg)
        server = self.start_server()
        status, _, body = self.request(server, "GET", preview.API_PATH)
        self.assertEqual(status, 200)
        base = json.loads(body).get("baseUrl")
        self.assertEqual(base, "/_ade-project/field%20notes/")
        path = urljoin(base, "../project%20images/scale%20drawing.svg?revision=1")

        origin = {"Origin": f"http://127.0.0.1:{server.server_port}", "Sec-Fetch-Site": "same-origin"}
        status, headers, body = self.request(server, "GET", path, headers=origin)
        self.assertEqual((status, body), (200, svg))
        self.assertEqual(headers["Content-Type"], "image/svg+xml")
        self.assertEqual(headers["Content-Security-Policy"], "sandbox")
        self.assertEqual(headers["Cache-Control"], "no-store")
        status, headers, body = self.request(server, "HEAD", path, headers=origin)
        self.assertEqual((status, body), (200, b""))
        self.assertEqual(headers["Content-Length"], str(len(svg)))

    def test_project_images_require_a_local_request_and_a_contained_image_path(self):
        private_file = self.document.with_suffix(".asc")
        private_file.write_text("= Private document\n", encoding="utf-8")
        outside = self.profile.root.parent / "outside.png"
        outside.write_bytes(b"Not part of the project.")
        (private_file.parent / "source.png").symlink_to(private_file)
        (private_file.parent / "escape.png").symlink_to(outside)
        (private_file.parent / "folder.png").mkdir()
        (private_file.parent / "allowed.png").write_bytes(b"PNG fixture")
        server = self.start_server()

        for headers in ({"Host": "example.test"}, {"Origin": "http://example.test"},
                        {"Sec-Fetch-Site": "same-site"}):
            with self.subTest(headers=headers):
                status, _, _ = self.request(server, "GET", "/_ade-project/chapters/allowed.png",
                                            headers=headers)
                self.assertEqual(status, 403)

        for path in ("/_ade-project/", "/_ade-project/chapters/",
                     "/_ade-project/chapters/field%20guide.asc", "/_ade-project/chapters/source.png",
                     "/_ade-project/chapters/escape.png", "/_ade-project/chapters/folder.png",
                     "/_ade-project/%2e%2e/outside.png", "/_ade-project/%00.png"):
            with self.subTest(path=path):
                self.assertEqual(self.request(server, "GET", path)[0], 404)

    def test_serves_project_audio_and_video_with_playable_content_types(self):
        (self.document.parent / "spoken notes.mp3").write_bytes(b"MP3 fixture")
        (self.document.parent / "walkthrough.MP4").write_bytes(b"MP4 fixture")
        server = self.start_server()
        _, _, payload = self.request(server, "GET", preview.API_PATH)
        base = json.loads(payload)["baseUrl"]

        for filename, content_type, expected in (
            ("spoken%20notes.mp3", "audio/mpeg", b"MP3 fixture"),
            ("walkthrough.MP4", "video/mp4", b"MP4 fixture"),
        ):
            with self.subTest(filename=filename):
                path = urljoin(base, filename)
                status, headers, body = self.request(server, "GET", path)
                self.assertEqual((status, body), (200, expected))
                self.assertEqual(headers["Content-Type"], content_type)
                self.assertEqual(headers["Accept-Ranges"], "bytes")
                self.assertEqual(headers["Cross-Origin-Resource-Policy"], "same-origin")
                self.assertEqual(headers["X-Content-Type-Options"], "nosniff")
                status, headers, body = self.request(server, "HEAD", path, headers={"Range": "bytes=1-3"})
                self.assertEqual((status, body), (200, b""))
                self.assertEqual(headers["Content-Length"], str(len(expected)))
                self.assertEqual(headers["Accept-Ranges"], "bytes")

    def test_supports_bounded_open_and_suffix_ranges_for_media_playback(self):
        media = bytes(range(256)) * 300
        (self.document.parent / "loop.webm").write_bytes(media)
        server = self.start_server()
        path = "/_ade-project/chapters/loop.webm"
        for value, start, end in (
            ("bytes=4-9", 4, 9),
            ("bytes=256-", 256, len(media) - 1),
            ("Bytes=-3", len(media) - 3, len(media) - 1),
            (f"bytes={len(media) - 2}-{len(media) + 10}", len(media) - 2, len(media) - 1),
        ):
            with self.subTest(value=value):
                status, headers, body = self.request(server, "GET", path, headers={"Range": value})
                self.assertEqual(status, 206)
                self.assertEqual(body, media[start:end + 1])
                self.assertEqual(headers["Content-Range"], f"bytes {start}-{end}/{len(media)}")
                self.assertEqual(headers["Content-Length"], str(end - start + 1))
                self.assertEqual(headers["Content-Type"], "video/webm")

        for value in (f"bytes={len(media)}-", "bytes=9-3", "bytes=-0"):
            with self.subTest(value=value):
                status, headers, body = self.request(server, "GET", path, headers={"Range": value})
                self.assertEqual((status, body), (416, b""))
                self.assertEqual(headers["Content-Range"], f"bytes */{len(media)}")

        for headers in ({"Range": "bytes=0-1,4-5"}, {"Range": "items=0-4"},
                        {"Range": "bytes=0-4", "If-Range": '"unknown-version"'}):
            with self.subTest(headers=headers):
                status, response_headers, body = self.request(server, "GET", path, headers=headers)
                self.assertEqual((status, body), (200, media))
                self.assertNotIn("Content-Range", response_headers)

    def test_project_media_keeps_the_existing_local_origin_and_path_boundary(self):
        outside = self.profile.root.parent / "outside.mp4"
        outside.write_bytes(b"Outside project")
        (self.document.parent / "gone.mp4").symlink_to(outside)
        (self.document.parent / "aliased.mp4").symlink_to(self.document)
        (self.document.parent / "local.m4a").write_bytes(b"Local audio")
        server = self.start_server()

        for path in ("gone.mp4", "aliased.mp4", "local.m4a/", "%2e%2e/local.m4a"):
            with self.subTest(path=path):
                status, _, _ = self.request(server, "GET", f"/_ade-project/chapters/{path}")
                self.assertEqual(status, 404)
        for headers in ({"Host": "other.test"}, {"Origin": "http://other.test"},
                        {"Sec-Fetch-Site": "same-site"}):
            with self.subTest(headers=headers):
                status, _, _ = self.request(server, "GET", "/_ade-project/chapters/local.m4a",
                                            headers={**headers, "Range": "bytes=0-1"})
                self.assertEqual(status, 403)

    def test_rejects_invalid_preview_requests_before_rendering(self):
        server = self.start_server()
        cases = (
            ("application/json", '{"source": "draft", "path": "another.adoc"}', 400),
            ("application/json", '{"source": "draft", "document": "../other.adoc"}', 400),
            ("application/json", '{"source": "draft", "document": "other.pdf"}', 400),
            ("application/json", '{"source": "\\ud800"}', 400),
            ("text/plain", "= Draft", 415),
            ("application/json", '{"source": "FAIL"}', 422),
        )
        for content_type, body, expected in cases:
            with self.subTest(body=body):
                status, _, data = self.request(server, "POST", preview.API_PATH, body,
                                               {"Content-Type": content_type})
                self.assertEqual(status, expected)
                self.assertTrue(json.loads(data)["error"])


if __name__ == "__main__":
    unittest.main()

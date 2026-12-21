"""Run in the existing Skill OCI image with /skill and writable /work mounts."""
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, '/skill/scripts')
import render_deck
from check_layout import broken_text_code, inspect
from render_deck import ContentError, render


class DiagramTests(unittest.TestCase):
    def test_authoring_example_and_declared_tools(self):
        root = Path('/skill')
        manifest = json.loads((root / 'context-stages.json').read_text())
        self.assertTrue(manifest['auto_activate_entry'])
        self.assertEqual(set(manifest['entry_tools']), {'sandbox_run', 'tavily_search', 'tavily_extract'})
        example = next(json.loads(line) for line in (root / 'SKILL.md').read_text().splitlines()
                       if line.startswith('    {"runtime"'))
        self.assertEqual(example['entrypoint'], 'skill/scripts/render_deck.py')
        with tempfile.TemporaryDirectory(dir='/work') as directory:
            import subprocess
            for path, content in example['files'].items():
                (Path(directory) / path).write_text(content)
            result = subprocess.run([sys.executable, '/' + example['entrypoint'], *example['arguments']],
                                    cwd=directory, capture_output=True, text=True, check=True)
            self.assertEqual(json.loads(result.stdout)['slides'], 2)
            self.assertTrue((Path(directory) / example['output_files'][0]).is_file())

    def test_missing_comparison_title_is_rejected_then_corrected_locally(self):
        with tempfile.TemporaryDirectory(dir='/work') as directory:
            output = Path(directory) / 'report.pptx'
            table = {'layout': 'comparison', 'columns': ['模块', '说明'], 'rows': [['执行', '日志']]}
            data = {'slides': [table]}
            with self.assertRaisesRegex(ContentError, r'slides\[0\].title'):
                render(data, output)
            self.assertFalse(output.exists())
            saved = json.loads(output.with_name('.report.pptx.content.json').read_text())
            self.assertEqual(saved, data)
            saved['slides'][0]['title'] = '模块分工'
            self.assertEqual(render(saved, output)['slides'], 1)

    def test_native_table_portability_check_remains_enabled(self):
        from pptx import Presentation
        from pptx.util import Inches
        with tempfile.TemporaryDirectory(dir='/work') as directory:
            output = Path(directory) / 'table.pptx'
            pres = Presentation()
            slide = pres.slides.add_slide(pres.slide_layouts[6])
            cell = slide.shapes.add_table(1, 1, 0, 0, Inches(3), Inches(1)).table.cell(0, 0)
            cell.text = '中文示例'
            pres.save(output)
            codes = {err['code'] for err in inspect(output, table_overlap=True)['errors']}
            self.assertIn('cjk_table_font_not_portable', codes)
            self.assertIn('cjk_table_language_mismatch', codes)

    def test_editable_arrows_pagination_notes_and_existing_process(self):
        from pptx import Presentation
        from pptx.enum.shapes import MSO_SHAPE
        with tempfile.TemporaryDirectory(dir='/work') as directory:
            output = Path(directory) / 'report.pptx'
            items = [dict(heading=f'层级{i}', text=f'第{i}个步骤', notes='来源保留') for i in range(6)]
            data = {'slides': [dict(layout=kind, title='技术分享', items=items[:count])
                               for kind, count in [('architecture', 5), ('flow', 6), ('process', 2)]]}
            self.assertEqual(render(data, output)['slides'], 4)
            slides = list(Presentation(output).slides)
            for slide, arrow, count in zip(slides, [MSO_SHAPE.DOWN_ARROW, MSO_SHAPE.RIGHT_ARROW,
                                                    MSO_SHAPE.RIGHT_ARROW, MSO_SHAPE.RIGHT_ARROW], [4, 3, 1, 0]):
                self.assertEqual(sum(s.auto_shape_type == arrow for s in slide.shapes
                                     if s.shape_type == 1), count)
                self.assertIn('来源保留', slide.notes_slide.notes_text_frame.text)
            text = ''.join(s.text for slide in slides[1:3] for s in slide.shapes)
            for item in items:
                self.assertEqual(text.count(item['text']), 1)

    def test_invalid_diagram_is_not_published(self):
        with tempfile.TemporaryDirectory(dir='/work') as directory:
            output = Path(directory) / 'report.pptx'
            for items in ([], [{'heading': '孤立', 'text': '节点'}], [{'heading': '缺失'}] * 2):
                with self.assertRaises(ContentError):
                    render({'slides': [dict(layout='flow', title='流程', items=items)]}, output)
                self.assertFalse(output.exists())


class PaletteTests(unittest.TestCase):
    def test_invalid_palette_diagnostic_identifies_exact_contract_and_retains_content(self):
        for palette, message in [({'primary': '142D40'}, 'unsupported key'),
                                 ({'ink': '#142D40'}, 'without #'),
                                 ({'accent': ['007F86']}, 'without #')]:
            with self.subTest(palette=palette), tempfile.TemporaryDirectory(dir='/work') as directory:
                output = Path(directory) / 'report.pptx'
                data = {'title': 'Exact saved input', 'palette': palette,
                        'slides': [{'layout': 'cover', 'title': '中国经济', 'subtitle': '已确认的统计期'}]}
                with self.assertRaisesRegex(ContentError, message):
                    render(data, output)
                self.assertEqual(json.loads(output.with_name('.report.pptx.content.json').read_text()), data)
                self.assertFalse(output.exists())

    def test_default_and_supported_palette_render_real_pptx(self):
        for palette in [None, {'ink': '142D40', 'accent': '007f86'}]:
            with self.subTest(palette=palette), tempfile.TemporaryDirectory(dir='/work') as directory:
                output = Path(directory) / 'report.pptx'
                data = {'slides': [{'layout': 'cover', 'title': '中国经济', 'subtitle': '已确认的统计期'}]}
                if palette is not None:
                    data['palette'] = palette
                result = render(data, output)
                self.assertTrue(output.is_file())
                self.assertEqual(result['slides'], 1)


class TextIntegrityTests(unittest.TestCase):
    def test_renderer_imports_the_shared_text_checker(self):
        self.assertIs(render_deck.broken_text_code, broken_text_code)

    def test_valid_unicode_and_whitespace_are_accepted_without_rewriting(self):
        for text in ('', '中国经济与人工智能', 'English 123', 'café Über Ångström',
                     'Ελληνικά العربية', '🤖 👨\u200d👩\u200d👧', '价格 £20 / €15',
                     'https://example.test/a?x=1&y=2', '第一行\n第二行\r\n\tAI'):
            with self.subTest(text=text):
                self.assertIsNone(broken_text_code(text))

    def test_replacement_controls_and_invalid_unicode_are_rejected(self):
        for text, code in [('损坏\ufffd文字', 'replacement_character'),
                           ('bad\x00text', 'control_character'),
                           ('bad\x07text', 'control_character'),
                           ('bad\x7ftext', 'control_character'),
                           ('bad\x85text', 'control_character'),
                           ('bad\ud800text', 'invalid_unicode_surrogate'),
                           ('bad\udffftext', 'invalid_unicode_surrogate')]:
            with self.subTest(text=repr(text)):
                self.assertEqual(broken_text_code(text), code)

    def test_reversible_cjk_mojibake_is_rejected_in_mixed_text(self):
        for encoding in ('latin-1', 'cp1252'):
            damaged = '中'.encode('utf-8').decode(encoding)
            for text in (damaged, 'prefix ' + damaged, '正常标题：' + damaged + '，尾注'):
                with self.subTest(encoding=encoding, text=text):
                    self.assertEqual(broken_text_code(text), 'reversible_cjk_mojibake')

    def test_damaged_copy_is_saved_exactly_without_publishing_a_deck(self):
        for text in ('损坏\ufffd文字', 'bad\x00text', '中'.encode('utf-8').decode('latin-1')):
            with self.subTest(text=repr(text)), tempfile.TemporaryDirectory(dir='/work') as directory:
                output = Path(directory) / 'report.pptx'
                data = {'slides': [{'layout': 'cover', 'title': text}]}
                with self.assertRaisesRegex(ContentError, 'damaged text encoding'):
                    render(data, output)
                self.assertEqual(json.loads(output.with_name('.report.pptx.content.json').read_text()), data)
                self.assertFalse(output.exists())

    def test_multilingual_copy_survives_actual_pptx_generation(self):
        from pptx import Presentation
        with tempfile.TemporaryDirectory(dir='/work') as directory:
            output = Path(directory) / 'report.pptx'
            data = {'slides': [{'layout': 'cover', 'title': '中文 AI', 'subtitle': 'café €20 · 🤖'}]}
            result = render(data, output)
            self.assertEqual(result['slides'], 1)
            deck = Presentation(output)
            text = '\n'.join(s.text for s in deck.slides[0].shapes if s.has_text_frame)
            self.assertIn('中文 AI', text)
            self.assertIn('café €20 · 🤖', text)
            self.assertEqual(json.loads(output.with_name('.report.pptx.content.json').read_text()), data)
            self.assertEqual(inspect(output)['status'], 'passed')

    def test_existing_geometry_rejection_is_preserved(self):
        from pptx import Presentation
        from pptx.util import Inches
        with tempfile.TemporaryDirectory(dir='/work') as directory:
            output = Path(directory) / 'invalid.pptx'
            deck = Presentation()
            slide = deck.slides.add_slide(deck.slide_layouts[6])
            shape = slide.shapes.add_textbox(Inches(-1), Inches(1), Inches(2), Inches(1))
            shape.text = '中文 text'
            deck.save(output)
            result = inspect(output)
            self.assertEqual(result['status'], 'failed')
            self.assertTrue(any(error['code'] == 'text_outside_slide' for error in result['errors']))



class PresentationStyleTests(unittest.TestCase):
    def test_short_rows_use_side_by_side_height_before_pagination(self):
        items = [dict(heading=f'Object {i}', text='One concise definition') for i in range(4)]
        slides = render_deck.Composer({'slides': [dict(layout='rows', title='Objects', items=items)]}).compose().slides
        self.assertEqual(len(slides), 1)
        labels = [s.text for s in slides[0].shapes if s.has_text_frame]
        self.assertTrue(all(item['heading'] in labels for item in items))

    def test_layers_follow_data_and_remain_editable(self):
        from pptx.enum.shapes import MSO_SHAPE_TYPE
        for count in (3, 4):
            items = [dict(heading=f'模块{i}', text='职责与边界') for i in range(count)]
            deck = render_deck.Composer({'slides': [
                dict(layout='cover', title='系统设计'),
                dict(layout='architecture', title='模块', items=items),
            ]}).compose()
            for page in deck.slides:
                self.assertFalse(any(s.shape_type == MSO_SHAPE_TYPE.PICTURE for s in page.shapes))
                planes = [s for s in page.shapes if s.shape_type == MSO_SHAPE_TYPE.FREEFORM and s.width.inches > 3]
                self.assertEqual(len(planes), count)

    def test_caption_breaks_at_punctuation_without_losing_copy(self):
        c = render_deck.Composer({})
        sentence = '从滑动窗口到分层记忆：让长对话不失忆、不超窗、不失控'
        wrapped, _ = c.wrap(sentence, 7.75, 22, 'subtitle')
        self.assertIn('：\n', wrapped)
        self.assertEqual(wrapped.replace('\n', ''), sentence)
        self.assertEqual(c.wrap('生成结构化摘要', 2.13, 18, 'body')[0], '生成结构化摘要')

    def test_dense_tradeoff_and_long_process_retain_all_items(self):
        from pptx import Presentation
        items = [dict(heading='阶段'+str(i), text=('Planning and delivery. ' * 5)+f'end{i}x') for i in range(10)]
        data = {'slides': [dict(layout='tradeoff', title='Options', items=items[:3]),
                           dict(layout='process', title='Roadmap', items=items)]}
        with tempfile.TemporaryDirectory(dir='/work') as directory:
            dst = Path(directory) / 'dense.pptx'
            self.assertGreater(render(data, dst)['slides'], 2)
            slides = list(Presentation(dst).slides)
            text = ''.join(s.text for slide in slides for s in slide.shapes if s.has_text_frame).replace('\n', '')
            for i in range(10):
                self.assertEqual(text.count(f'end{i}x'), 2 if i < 3 else 1)
            self.assertIn('10', text)

    def test_focus_and_dense_fallback_keep_notes(self):
        for long in (False, True):
            items = [dict(heading=f'Module {i}', text='Read the current record. ' * (5 if long else 1)) for i in range(3)]
            pages = [dict(layout='cards', title='Migration check', items=items, notes='source') for _ in range(3)]
            slides = render_deck.Composer({'slides': pages}).compose().slides
            for page in slides:
                self.assertEqual(page.notes_slide.notes_text_frame.text, 'source')
            self.assertEqual(sum(s.text=='Migration check' for s in slides[0].shapes if s.has_text_frame), 1)


if __name__ == '__main__':
    unittest.main()

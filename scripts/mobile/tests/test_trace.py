import csv
import importlib.util
import io
import json
from pathlib import Path
import sqlite3
import sys
import tempfile
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location("mobile_trace", Path(__file__).resolve().parents[1] / "trace.py")
trace = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = trace
SPEC.loader.exec_module(trace)


class SqlBehavior(unittest.TestCase):
    def setUp(self):
        self.db = sqlite3.connect(":memory:")
        self.db.executescript("""
        CREATE TABLE trace_bounds(start_ts INTEGER, end_ts INTEGER);
        INSERT INTO trace_bounds VALUES(1000000000,1100000000);
        CREATE TABLE process(upid INTEGER,pid INTEGER,name TEXT);
        INSERT INTO process VALUES(1,100,'io.github.giligili'),(2,200,'/system/bin/surfaceflinger'),(3,300,'private.other');
        CREATE TABLE thread(utid INTEGER,tid INTEGER,upid INTEGER,name TEXT);
        INSERT INTO thread VALUES(10,100,1,'private-main-name'),(11,101,1,'RenderThread'),(12,102,1,'nsh-images-0'),(13,103,1,'private-worker'),(30,300,3,'RenderThread');
        CREATE TABLE sched(ts INTEGER,dur INTEGER,utid INTEGER);
        INSERT INTO sched VALUES(990000000,20000000,10),(1020000000,5000000,11),(1030000000,7000000,12),(1040000000,3000000,13),(1000000000,90000000,30);
        CREATE TABLE actual_frame_timeline_slice(upid INTEGER,surface_frame_token INTEGER,display_frame_token INTEGER,layer_name TEXT,ts INTEGER,dur INTEGER,on_time_finish INTEGER,jank_type TEXT,present_type TEXT);
        CREATE TABLE expected_frame_timeline_slice(upid INTEGER,surface_frame_token INTEGER,layer_name TEXT,ts INTEGER,dur INTEGER);
        CREATE TABLE stats(name TEXT,severity TEXT,value INTEGER);
        INSERT INTO stats VALUES('test_loss','data_loss',3),('test_error','error',2),('test_info','info',999);
        """)
        layer = "TX - io.github.giligili/com.longbridge.nsh.MainActivity#private"
        video = "SurfaceView[io.github.giligili/com.longbridge.nsh.MainActivity](BLAST)#private"
        rows = [(1,11,21,layer,1000000000,15000000,1,'None','On-time Present'),
                (1,12,22,layer,1020000000,25000000,0,'App Deadline Missed','Late Present'),
                (1,13,23,video,1050000000,10000000,1,'None','On-time Present'),
                (2,0,21,None,1000000000,20000000,1,'None','On-time Present'),
                (2,0,22,None,1020000000,40000000,1,'None','Late Present'),
                (2,0,23,None,1050000000,20000000,1,'None','On-time Present'),
                (3,14,24,'private-content-url',1000000000,10000000,0,'Private','Late Present')]
        self.db.executemany('INSERT INTO actual_frame_timeline_slice VALUES(?,?,?,?,?,?,?,?,?)',rows)
        self.db.executemany('INSERT INTO expected_frame_timeline_slice VALUES(?,?,?,?,?)',[(1,11,layer,1000000000,16666667),(1,12,layer,1020000000,16666667),(1,13,video,1050000000,16666667)])

    def tearDown(self):
        self.db.close()

    def result(self, kind, **kwargs):
        cursor = self.db.execute(trace.queries(**kwargs)[kind])
        output = io.StringIO()
        writer = csv.writer(output)
        writer.writerow([col[0] for col in cursor.description])
        writer.writerows(cursor.fetchall())
        return trace.parse_result(output.getvalue(), kind)

    def test_frames_link_display_present_not_app_completion_and_drop_private_names(self):
        rows = self.result('frames')
        main = next(row for row in rows if row['class']=='main_window_candidate')
        self.assertEqual(main['frame_rows'],2)
        self.assertEqual(main['deadline_exceeded_frames'],1)
        self.assertEqual(main['jank_frames'],1)
        self.assertEqual(main['app_deadline_jank_frames'],1)
        self.assertEqual(main['present_interval_avg_ms'],40)
        self.assertEqual(main['interval_count'],1)
        self.assertNotIn('private',json.dumps(rows))
        self.assertNotIn('io.github',json.dumps(rows))
        self.assertEqual(len(rows),2)

    def test_cpu_clips_window_and_only_attributes_app_threads(self):
        rows = {row['class']:row for row in self.result('cpu')}
        self.assertEqual(rows['main']['cpu_ms'],10)
        self.assertEqual(rows['render_thread']['cpu_ms'],5)
        self.assertEqual(rows['nsh_images']['cpu_ms'],7)
        self.assertEqual(sum(row['cpu_ms'] for row in rows.values()),25)
        clipped = self.result('cpu',offset=0.02,window=0.01)
        self.assertEqual(clipped,[{'class':'render_thread','thread_count':1,'sched_slices':1,'cpu_ms':5.0}])

    def test_ambiguous_expected_or_display_is_not_guessed(self):
        self.db.execute('INSERT INTO expected_frame_timeline_slice SELECT * FROM expected_frame_timeline_slice WHERE surface_frame_token=12')
        self.db.execute('INSERT INTO actual_frame_timeline_slice SELECT upid,surface_frame_token,display_frame_token,layer_name,ts,dur+100,on_time_finish,jank_type,present_type FROM actual_frame_timeline_slice WHERE surface_frame_token=0 AND display_frame_token=22')
        main = next(row for row in self.result('frames') if row['class']=='main_window_candidate')
        self.assertEqual(main['expected_matched_frames'],1)
        self.assertEqual(main['display_linked_frames'],1)
        self.assertEqual(main['interval_count'],0)
        self.assertIsNone(main['present_interval_avg_ms'])

    def test_quality_is_numeric_and_missing_video_is_not_zero_fps(self):
        self.assertEqual(self.result('quality'),[{'data_loss_stat_count':1,'error_stat_count':1}])
        self.db.execute("DELETE FROM actual_frame_timeline_slice WHERE layer_name LIKE 'SurfaceView%'")
        self.assertEqual(len(self.result('frames')),1)
        coverage = self.result('coverage')[0]
        self.assertEqual(coverage,{'window_s':0.1,'process_count':1,'sched_present':1})


class Protection(unittest.TestCase):
    def test_binary_stream_is_private_bounded_and_stderr_never_enters_trace(self):
        with tempfile.TemporaryDirectory() as temporary:
            raw=Path(temporary)/'raw.pftrace'
            command=[sys.executable,'-c',"import sys; sys.stdin.read(); sys.stdout.buffer.write(b'\\x0a\\x00'); sys.stderr.write('private diagnostic')"]
            self.assertEqual(trace.stream_capture(command,'config',raw,2),2)
            self.assertEqual(raw.read_bytes(),b'\x0a\x00')
            self.assertEqual(raw.stat().st_mode & 0o777,0o600)
            with self.assertRaises(trace.bench.BenchError):
                trace.stream_capture(command,'config',raw,2)
            self.assertEqual(raw.read_bytes(),b'\x0a\x00')

    def test_empty_nonzero_overflow_and_timeout_streams_fail(self):
        for code,limit,timeout in [("pass",64,2),("import sys; sys.stdout.write('x'); sys.exit(1)",64,2),
                                   ("import sys; sys.stdout.write('x'*100)",64,2),
                                   ("import time; time.sleep(5)",64,0.1)]:
            with self.subTest(code=code),tempfile.TemporaryDirectory() as temporary:
                raw=Path(temporary)/'raw.pftrace'
                with self.assertRaises(trace.bench.BenchError):
                    trace.stream_capture([sys.executable,'-c',code],'config',raw,timeout,limit)
                self.assertLessEqual(raw.stat().st_size,limit)

    def test_installed_native_processor_accepts_empty_trace_and_actual_sql(self):
        tool=trace.ROOT/'.mobile/toolchains/tools/trace_processor_shell'
        if not tool.is_file(): self.skipTest('local native processor not installed')
        try:
            tool=trace.native_tool(tool)
        except trace.bench.BenchError:
            self.skipTest('local processor is not a native executable')
        with tempfile.TemporaryDirectory() as temporary:
            raw=Path(temporary)/'empty.pftrace'
            raw.write_bytes(b'\x0a\x00')
            result=trace.analyze(raw,tool,0,None)
        self.assertEqual(result['coverage']['rows'][0]['process_count'],0)
        self.assertEqual(result['frames']['status'],'no_rows')
        self.assertEqual(result['cpu']['status'],'no_rows')
        self.assertEqual(result['quality']['rows'][0]['error_stat_count'],0)

    def test_owned_raw_is_removed_after_interrupt_and_retention_is_explicit(self):
        for interrupted, keep in [(True, False), (False, False), (False, True)]:
            with self.subTest(interrupted=interrupted, keep=keep), tempfile.TemporaryDirectory() as temporary:
                root=Path(temporary)
                tool=root/'tool'
                tool.write_bytes(b'\x7fELF')
                tool.chmod(0o700)
                instances=[]
                class FakeDevice:
                    def __init__(self,serial,port,raw):
                        self.raw,self.trace_bytes=raw,0
                        self.calls,self.command_seconds,self.failures=0,0,{}
                        instances.append(self)
                    def verify(self): return 'GiliGiliTablet'
                    def run(self,*args): return '36'
                    def capture_trace(self,duration):
                        self.trace_bytes=2
                        self.raw.write_bytes(b'\x0a\x00')
                        if interrupted: raise KeyboardInterrupt()
                args=['capture','--serial','emulator-5588','--processor',str(tool)]
                if keep: args.append('--keep-raw')
                with patch.object(trace,'ROOT',root),patch.object(trace,'Device',FakeDevice),patch.object(trace,'analyze',return_value={}),patch('builtins.print'):
                    result=trace.main(args)
                self.assertEqual(result,130 if interrupted else 0)
                self.assertEqual(instances[0].raw.exists(),keep)
                saved=json.loads(next((root/'.mobile/tmp/measurements').glob('*/trace-summary.json')).read_text())
                self.assertEqual(saved['raw_retained'],keep)
                self.assertNotIn(str(root),json.dumps(saved))

    def test_only_whitelisted_numeric_results_can_escape(self):
        for output in ['class,thread_count,sched_slices,cpu_ms\nprivate-user,1,2,3\n',
                       'class,thread_count,sched_slices,cpu_ms\nmain,1,2,https://secret.invalid\n',
                       'class,thread_count,sched_slices,cpu_ms,secret\nmain,1,2,3,private\n',
                       'class,thread_count,sched_slices,cpu_ms\nmain,1,2,nan\n']:
            with self.assertRaises(trace.bench.BenchError):
                trace.parse_result(output,'cpu')

    def test_config_has_no_logs_screenshots_or_arbitrary_app_text(self):
        value = trace.config(10)
        self.assertIn('android.surfaceflinger.frametimeline',value)
        self.assertIn('sched/sched_switch',value)
        self.assertNotIn('android.log',value)
        self.assertNotIn('atrace',value)
        self.assertNotIn('screenshot',value)
        self.assertIn('duration_ms: 10000',value)
        self.assertNotIn('write_into_file',value)
        self.assertNotIn('file_write_period_ms',value)
        self.assertNotIn('flush_period_ms',value)
        self.assertNotIn('max_file_size_bytes',value)
        for duration in [float('nan'),float('inf'),0,121]:
            with self.assertRaises(trace.bench.BenchError): trace.config(duration)

    def test_device_guard_rejects_foreign_avd_and_commands(self):
        calls=[]
        def runner(command):
            calls.append(command)
            return ('device\n' if command[-1:] == ['get-state'] else 'PersonalPhone\nOK\n'),'ok'
        device = trace.Device('emulator-5588',5097,Path('/private/raw.pftrace'),runner)
        with self.assertRaises(trace.bench.BenchError): device.capture_trace(10)
        self.assertFalse(any('perfetto' in command or 'pull' in command for command in calls))
        for args in [('shell','am','force-stop',trace.PACKAGE),('shell','input','keyevent','HOME'),
                     ('shell','rm','-f','/unrelated'),('pull','/unrelated','/private'),('shell','perfetto','--attach=foreign','--stop')]:
            self.assertFalse(device.allowed(args))
        with self.assertRaises(trace.bench.BenchError): trace.Device('private-physical-device',5037,Path('/private/raw'))

    def test_allowed_avd_uses_only_shell_v2_binary_transport(self):
        def runner(command):
            if command[-1:] == ['get-state']: return 'device\n','ok'
            if command[-3:] == ['emu','avd','name']: return 'GiliGiliTV\nOK\n','ok'
            return '123\n','ok'
        device=trace.Device('emulator-5586',5097,Path('/private/raw'),runner)
        with patch.object(trace,'stream_capture',return_value=2) as stream:
            device.capture_trace(5)
        command,text_config,raw,timeout=stream.call_args.args
        self.assertEqual(command[-8:],['shell','-T','perfetto','--txt','-c','-','-o','-'])
        self.assertEqual(timeout,25)
        self.assertEqual(device.trace_bytes,2)
        self.assertNotIn('write_into_file',text_config)

    def test_args_no_physical_or_offline_retention_and_no_url_input_resolution(self):
        for args in [['capture','--serial','physical'],['analyze','--input','local','--keep-raw'],['capture','--serial','emulator-5588','--input','local']]:
            with self.assertRaises(trace.bench.BenchError): trace.arguments(args)
        with self.assertRaises(trace.bench.BenchError): trace.queries(float('nan'))
        self.assertEqual(trace.arguments(['capture','--serial','emulator-5588']).duration,10)

    def test_private_directory_and_script_wrappers_rejected(self):
        with tempfile.TemporaryDirectory() as temporary, patch.object(trace,'ROOT',Path(temporary)):
            _, directory=trace.allocate()
            self.assertEqual(directory.stat().st_mode & 0o777,0o700)
            tool=Path(temporary)/'tool'
            tool.write_text('#!/bin/sh\nexit 0\n')
            tool.chmod(0o700)
            with self.assertRaises(trace.bench.BenchError): trace.native_tool(tool)
        with tempfile.TemporaryDirectory() as temporary, patch.object(trace,'ROOT',Path(temporary)):
            root=Path(temporary)
            (root/'outside').mkdir()
            (root/'.mobile').symlink_to(root/'outside',target_is_directory=True)
            with self.assertRaises(trace.bench.BenchError): trace.allocate()


if __name__ == '__main__':
    unittest.main()

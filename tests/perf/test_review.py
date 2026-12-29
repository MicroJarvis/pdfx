"""Negative controls for the release diagnostics. No screen or engine required."""
import csv
from pathlib import Path
import tempfile
import unittest
from review import action_rows, peak, presentation, ready_interval


class Review(unittest.TestCase):
    def test_gap_does_not_charge_probe_to_page_latency(self):
        rows=[[10,0,1,1,1,70], [85,1,2,1,0,1], [88,2,2,2,0,1], [100,3,2,2,1,2]]
        interval=ready_interval(rows)
        self.assertEqual((interval['ms'],interval['completionGapMs']),(90,22))
        self.assertEqual((interval['failed'],interval['wrongNav']),(2,1))
        self.assertEqual((interval['probeMs'],interval['betweenMs'],interval['maxBetweenMs']),(72,18,11))

    def test_peak_is_synchronized(self):
        def row(a,b):
            return {'2':['worker',0,a<<20], '5':['WebContent',0,b<<20]}
        result=peak([(1,2,row(15,1)), (3,4,row(3,14))])
        self.assertEqual((result['t'], result['footprint']), (3,17))

    def test_native_view_includes_partial_tiles_and_adjacent_page(self):
        from worker_long import viewport
        self.assertEqual(viewport(0,678),{(0,x,y) for x in (0,1024) for y in (0,1024)})
        self.assertEqual(viewport(1080,678),
                         {(0,x,2048) for x in (0,1024)} |
                         {(1,x,y) for x in (0,1024) for y in (0,1024)})

    def test_wrong_action_is_rejected(self):
        record={'pid':2,'events':['PERF 12 ["back",1,2]'], 'actions':[[11,12,13,{'2':[]}]]}
        with self.assertRaises(AssertionError):
            list(action_rows(record))

    def test_no_independent_recording_no_fps(self):
        with tempfile.TemporaryDirectory() as d:
            file=Path(d)/'frames.csv'
            frames=[[i*1000/60,i//2,1,1,1,0] for i in range(36000)]
            with file.open('w') as stream:
                writer=csv.writer(stream)
                writer.writerow(['t_ms','id','mod31','scroll_y','page'])
                for i,(t,y,*_) in enumerate(frames):
                    writer.writerow([t,i+1,(i+1)%31,y,1])
            data=presentation(file,frames)
            self.assertEqual(data['lost'],18000)
            self.assertLess(data['fps'][1],50)
            for column,wrong in [(4,0),(3,2),(1,1)]:
                old=frames[0][column]
                frames[0][column]=wrong
                with self.assertRaises(AssertionError):
                    presentation(file,frames)
                frames[0][column]=old
            lines=file.read_text().splitlines(keepends=True)
            file.write_text(''.join(lines[:-3]))
            with self.assertRaises(AssertionError):
                presentation(file,frames)


if __name__=='__main__':
    unittest.main()

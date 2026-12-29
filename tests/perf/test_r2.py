import json
import unittest
from check_r2 import journal, check_fault, lit_state


def fixture():
    def event(*values):
        return 'PERF 0 TRACE ' + json.dumps(values)
    return dict(rc=1, errors=[], plan='fault', events=[
        event(1,0,'request','tile',27,0,1024,4),
        'QUEUE tile', 'ACQUIRED tile 20', 'PIPE tile 20 55 256',
        event(2,1,'reply','tile','render_page',512),
        event(3,2,'paint','tile',27,0,1024,4,4,8,8),
        'PERF 4 ' + json.dumps(['frames',37,[[1,0,27,27,1,0]]*36+[[15002,0,27,23,0,0]]]),
        'PERF 5 ["failure","Error: persistent blank"]',
    ])


class Tail(unittest.TestCase):
    def test_lit_requires_screen_and_webkit(self):
        x=dict(plan='endurance',screen=[dict(locked=False,asleep=0) for _ in range(2)],
               events=['PERF 1 ["cold",5,10,"visible"]'])
        self.assertTrue(lit_state(x))
        x['events'].extend(['PERF 2 PROBE [11,"visibility","hidden"]',
                            'PERF 3 PROBE [12,"visibility","visible"]'])
        self.assertFalse(lit_state(x))
        x['events']=['PERF 1 ["cold",5,10,"visible",{"visibility":"visible","reduced":false}]']
        x['plan']='crop'
        self.assertTrue(lit_state(x))
        x['screen'][1]['asleep']=1
        self.assertFalse(lit_state(x))
        x['screen'][1]['asleep']=0
        x['events'].append('PERF 2 ["back",5,10,{"visibility":"hidden","reduced":false}]')
        self.assertFalse(lit_state(x))

    def test_complete_tail(self):
        check_fault(fixture())

    def test_missing_last_batch_or_missing_reply(self):
        for i in (4,6):
            x=fixture()
            del x['events'][i]
            with self.assertRaises(AssertionError):
                check_fault(x)

    def test_wrong_page_revision_or_origin(self):
        for key in (4,5,6,7,8):
            x=fixture()
            row=json.loads(x['events'][5].split(' TRACE ')[1])
            row[key]+=1
            x['events'][5]='PERF 1 TRACE '+json.dumps(row)
            with self.assertRaises(AssertionError):
                journal(x)

    def test_cancelled_is_not_painted(self):
        x=fixture()
        x['events'][5]='PERF 2 TRACE [3,2,"cancel","tile"]'
        counts=journal(x)
        self.assertEqual((counts['cancelled'],counts['unpainted'],counts['paints']),(1,1,0))


if __name__=='__main__':
    unittest.main()

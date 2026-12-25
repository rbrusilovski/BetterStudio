import json,random,sys;sys.path.insert(0,'/tmp/trial/benchmarks/search-by-meaning')
import candidate as c
P=[json.loads(l) for l in open('/tmp/work/base/passages.jsonl')]
json.dump([' > '.join(p['title'])+'\n'+p['text'] for p in P]+[q['q'] for q in json.load(open('/tmp/work/questions.json'))],open('/tmp/work/tt.json','w'))
json.dump(json.load(open('/tmp/work/ptoks.json'))+json.load(open('/tmp/work/qtoks.json')),open('/tmp/work/tw.json','w'))
random.seed(1); odd='áÉñüßİıŁøœÆﬁﬀªº½²Ⅷ…—–“”‘’«»¿¡·•→✓❌🎮👩‍🚀🇺🇸한글日本語かな中文العَرَبِيَّةहिन्दीไทย\u200b\u200d\ufeff\u00ad\u0000\x07\ufffd\u2028\u3000\u00a0\ue000Ωλж́ǆǅΣςẞ٣３Ａ｡、。＿‿\t\r\n _-#$%`~^|<>=+a b c the ing un able 123'
odd=list(odd); T=[''.join(random.choice(odd) for _ in range(random.randint(1,60))) for _ in range(20000)]+['a'*99,'a'*100,'a'*101,'é'*100,'한'*40]
t=c.Tokenizer.from_file('/tmp/model/tokenizer.json'); t.enable_truncation(256); t.no_padding()
json.dump(T,open('/tmp/work/ot.json','w')); json.dump([e.ids for e in t.encode_batch(T)],open('/tmp/work/ow.json','w'))

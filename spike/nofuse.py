import sys,json,time,numpy as np;sys.path.insert(0,'/tmp/trial/benchmarks/search-by-meaning')
import candidate as c, onnxruntime as o
m=c.Model('/tmp/model'); so=o.SessionOptions(); so.graph_optimization_level=o.GraphOptimizationLevel.ORT_ENABLE_BASIC
m.session=o.InferenceSession('/tmp/model/model_quantized.onnx',so,providers=['CPUExecutionProvider'])
P=c.Passages('/tmp/work/base/passages.jsonl'); s=time.time(); np.save('/tmp/work/pbasic.npy',m.vectors(P.texts())); print(time.time()-s)
np.save('/tmp/work/qbasic.npy',np.concatenate([m.vectors([q['q']]) for q in json.load(open('/tmp/work/questions.json'))]))

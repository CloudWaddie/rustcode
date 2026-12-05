#!/usr/bin/env python3
from PIL import Image, ImageChops
import sys, math
ref=Image.open(sys.argv[1] if len(sys.argv)>1 else '/home/ubuntu/repos/vscode-reference-editor.png').convert('RGB')
cl=Image.open(sys.argv[2] if len(sys.argv)>2 else '/home/ubuntu/repos/vscode-clone-editor.png').convert('RGB')
if ref.size!=cl.size: raise SystemExit(f'size mismatch {ref.size} {cl.size}')
w,h=ref.size
regions={
 'titlebar':(0,0,w,35),'infobar':(0,35,w,61),'activity':(0,61,48,868),
 'sidebar':(48,61,348,868),'editorchrome':(348,61,1150,118),'editorbody':(348,118,1150,868),
 'chat':(1150,61,w,868),'status':(0,868,w,h),'all':(0,0,w,h)}
print(f'{"region":14} {"MAE":>7} {"exact%":>7} {"<=2":>7} {"<=8":>7}')
diff=Image.new('RGB',(w,h))
rp,cp,dp=ref.load(),cl.load(),diff.load()
for name,box in regions.items():
 x0,y0,x1,y1=box; n=(x1-x0)*(y1-y0); total=exact=le2=le8=0
 for y in range(y0,y1):
  for x in range(x0,x1):
   a,b=rp[x,y],cp[x,y]; d=max(abs(a[0]-b[0]),abs(a[1]-b[1]),abs(a[2]-b[2])); total+=sum(abs(a[i]-b[i]) for i in range(3))/3
   exact+=d==0;le2+=d<=2;le8+=d<=8
   if name=='all': dp[x,y]=(min(255,d*4),max(0,30-d),max(0,30-d))
 print(f'{name:14} {total/n:7.2f} {exact/n*100:6.1f}% {le2/n*100:6.1f}% {le8/n*100:6.1f}%')
diff.save('/home/ubuntu/repos/vscode-clone-diff.png')
print('/home/ubuntu/repos/vscode-clone-diff.png')

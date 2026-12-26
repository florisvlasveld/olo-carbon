import json,re,sys
ref=json.load(open(sys.argv[1]))
norm=lambda t:re.sub(r"[^\w\s']"," ",t.lower().replace("’","'")).split()
for f in sys.argv[2:]:
    h=norm(open(f).read());R=[w for w,_ in ref];n,m=len(R),len(h)
    D=[list(range(m+1))]
    for i in range(1,n+1):
        p=D[-1];c=[i]
        for j in range(1,m+1):c.append(min(p[j]+1,c[j-1]+1,p[j-1]+(R[i-1]!=h[j-1])))
        D.append(c)
    e={"nl":[0,0,0],"en":[0,0,0]};i,j=n,m
    while i or j:
        L=ref[min(max(i,1),n)-1][1]
        if i and j and D[i][j]==D[i-1][j-1]+(R[i-1]!=h[j-1]): e[L][0]+=R[i-1]!=h[j-1];i-=1;j-=1
        elif i and D[i][j]==D[i-1][j]+1:e[L][1]+=1;i-=1
        else:e[L][2]+=1;j-=1
    t={L:sum(w==L for _,w in ref) for L in e}
    print(f"{f.split('/')[-1]:32s} all {100*D[n][m]/n:5.1f}%  "+"  ".join(f"{L} {100*sum(e[L])/t[L]:5.1f}% (sub {e[L][0]} del {e[L][1]} ins {e[L][2]})" for L in e))

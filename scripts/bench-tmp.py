import os,time,ctypes,mmap,fcntl,subprocess,sys
from concurrent.futures import ThreadPoolExecutor
# Times tiny writes with and without F_NOCACHE, and checks how to drop cached pages.
libc=ctypes.CDLL(None,use_errno=True)
libc.mmap.restype=ctypes.c_void_p; libc.mmap.argtypes=[ctypes.c_void_p,ctypes.c_size_t,ctypes.c_int,ctypes.c_int,ctypes.c_int,ctypes.c_longlong]
for f in ('munmap',): getattr(libc,f).argtypes=[ctypes.c_void_p,ctypes.c_size_t]
libc.msync.argtypes=[ctypes.c_void_p,ctypes.c_size_t,ctypes.c_int]; libc.mincore.argtypes=[ctypes.c_void_p,ctypes.c_size_t,ctypes.c_char_p]
def cached(p,drop=False):
    n=os.path.getsize(p); fd=os.open(p,os.O_RDONLY); a=libc.mmap(None,n,1,1,fd,0)
    if drop: r=libc.msync(a,n,2)
    pages=(n+mmap.PAGESIZE-1)//mmap.PAGESIZE; v=ctypes.create_string_buffer(pages); libc.mincore(a,n,v)
    libc.munmap(a,n); os.close(fd); return sum(b&1 for b in v.raw[:pages]),pages
def run(root,nocache,n=8000):
    d=f'{root}/b{nocache}'; os.makedirs(d); data=os.urandom(1500)
    def w(i):
        fd=os.open(f'{d}/{i}',os.O_WRONLY|os.O_CREAT,0o644)
        if nocache: fcntl.fcntl(fd,48,1)
        os.write(fd,data); os.close(fd)
    t=time.time()
    with ThreadPoolExecutor(8) as e: list(e.map(w,range(n)))
    a=time.time()-t; subprocess.run(['sync']); print('BENCH',root,'nocache' if nocache else 'normal',f'{n} files write {a:.2f}s, with sync {time.time()-t:.2f}s',flush=True); return d
for root in sys.argv[1:]:
    for nc in (0,1,): d=run(root,nc)
    p=f'{root}/b0/5'; open(p,'rb').read(); print('BENCH cached before',cached(p),'dropping',cached(p,True),'after',cached(p))
    p=f'{root}/large'; open(p,'wb').write(os.urandom(5_000_000)); os.system('sync'); print('BENCH large before',cached(p),'dropping',cached(p,True),'after',cached(p))

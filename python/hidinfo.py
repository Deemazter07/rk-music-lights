import ctypes as C
from ctypes import wintypes as W
import uuid
hid=C.WinDLL('hid'); sa=C.WinDLL('setupapi'); k=C.WinDLL('kernel32',use_last_error=True)
class G(C.Structure): _fields_=[('b',C.c_byte*16)]
class ID(C.Structure): _fields_=[('cb',W.DWORD),('g',G),('f',W.DWORD),('r',C.c_void_p)]
class CAPS(C.Structure): _fields_=[('Usage',C.c_ushort),('UsagePage',C.c_ushort),('In',C.c_ushort),('Out',C.c_ushort),('Feat',C.c_ushort),('res',C.c_ushort*17),('n',C.c_ushort*10)]
sa.SetupDiGetClassDevsW.restype=C.c_void_p; sa.SetupDiGetClassDevsW.argtypes=[C.c_void_p,C.c_void_p,C.c_void_p,W.DWORD]
sa.SetupDiEnumDeviceInterfaces.argtypes=[C.c_void_p,C.c_void_p,C.c_void_p,W.DWORD,C.c_void_p]
sa.SetupDiGetDeviceInterfaceDetailW.argtypes=[C.c_void_p,C.c_void_p,C.c_void_p,W.DWORD,C.c_void_p,C.c_void_p]
k.CreateFileW.restype=C.c_void_p; k.CreateFileW.argtypes=[W.LPCWSTR,W.DWORD,W.DWORD,C.c_void_p,W.DWORD,W.DWORD,C.c_void_p]
k.CloseHandle.argtypes=[C.c_void_p]
hid.HidD_GetPreparsedData.argtypes=[C.c_void_p,C.c_void_p]; hid.HidP_GetCaps.argtypes=[C.c_void_p,C.c_void_p]; hid.HidD_FreePreparsedData.argtypes=[C.c_void_p]
hid.HidP_GetValueCaps.argtypes=[C.c_int,C.c_void_p,C.c_void_p,C.c_void_p]
def paths():
    g=G(); hid.HidD_GetHidGuid(C.byref(g)); h=sa.SetupDiGetClassDevsW(C.byref(g),None,None,0x12); i=0
    while True:
        d=ID(); d.cb=C.sizeof(ID)
        if not sa.SetupDiEnumDeviceInterfaces(h,None,C.byref(g),i,C.byref(d)): break
        b=C.create_string_buffer(2048); C.c_uint32.from_buffer(b).value=8
        sa.SetupDiGetDeviceInterfaceDetailW(h,C.byref(d),b,2048,None,None); yield C.wstring_at(C.addressof(b)+4); i+=1
if __name__=='__main__':
    for p in paths():
        if 'vid_258a' not in p.lower(): continue
        h=k.CreateFileW(p,0,3,None,3,0,None); pp=C.c_void_p(); c=CAPS()
        hid.HidD_GetPreparsedData(h,C.byref(pp)); hid.HidP_GetCaps(pp,C.byref(c))
        print(p.split('#')[1],'page %04x usage %04x in %d out %d feat %d'%(c.UsagePage,c.Usage,c.In,c.Out,c.Feat))
        for t,nm in((0,'in'),(1,'out'),(2,'feat')):
            n=C.c_ushort(32); b=(C.c_ubyte*(72*32))()
            if hid.HidP_GetValueCaps(t,b,C.byref(n),pp)==0x110000:
                for j in range(n.value):
                    r=bytes(b[j*72:j*72+72]); print('   ',nm,'id',hex(r[2]),'bits',int.from_bytes(r[18:20],'little'),'count',int.from_bytes(r[20:22],'little'))
        hid.HidD_FreePreparsedData(pp); k.CloseHandle(h)

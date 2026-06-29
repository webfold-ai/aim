#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <time.h>
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#include <immintrin.h>
#include <pthread.h>
#include <stdatomic.h>
#if defined(__x86_64__) || defined(__i386__)
#define YIELD __asm__ volatile("pause":::"memory")
#elif defined(__aarch64__) || defined(__arm__)
#define YIELD __asm__ volatile("yield":::"memory")
#else
#define YIELD do{}while(0)
#endif
typedef unsigned short u16; typedef unsigned int u32;
int nThr=1; pthread_t ths[64]; atomic_int pSt=0, pDn=0;
void (*jFn)(int,int,int); int jTot;
void* wMain(void* a){ int t=(int)(long)a; int lGen=0;
 while(1){ int cGen; while((cGen=atomic_load_explicit(&pSt,memory_order_acquire))==lGen) YIELD;
  if(cGen==-1) break;
  int ch=(jTot+nThr-1)/nThr, s=t*ch, e=s+ch; if(e>jTot) e=jTot;
  if(s<e && jFn) jFn(t,s,e); atomic_fetch_add_explicit(&pDn,1,memory_order_release);
  lGen=cGen; } return 0; }
void pInit(int n){ nThr=n; for(int i=1;i<n;i++) pthread_create(&ths[i],0,wMain,(void*)(long)i); }
void pRun(int tot, void (*f)(int,int,int)){ if(nThr<=1){ f(0,0,tot); return; }
 jTot=tot; jFn=f; atomic_store_explicit(&pDn,1,memory_order_release); atomic_fetch_add_explicit(&pSt,1,memory_order_release);
 int ch=(jTot+nThr-1)/nThr, e=ch; if(e>jTot) e=jTot; if(0<e && jFn) jFn(0,0,e);
 while(atomic_load_explicit(&pDn,memory_order_acquire)<nThr) YIELD; }
int H,L,NH,NKV,HD,DFF,VOC; double THETA,EPS; long EMB,NORMW,LMHEAD;
long LN1[512],LN2[512],QW[512],QB[512],KW[512],KB[512],VW[512],VB[512],OW[512],GW[512],UW[512],DW[512],QN[512],KN[512];
const u16* B; const unsigned char* Bb;
static inline double Wt(long bo,long i){ u32 u=((u32)B[bo/2+i])<<16; float f; memcpy(&f,&u,4); return (double)f; }
static inline double rf32(long bo){ u32 u; memcpy(&u,Bb+bo,4); float f; memcpy(&f,&u,4); return (double)f; }
static inline int codeN(long bo,long idx,int w){ long bit=idx*(long)w; int b0=Bb[bo+bit/8],b1=Bb[bo+bit/8+1]; return (((b1<<8)|b0)>>(bit%8))&((1<<w)-1); }
static inline void fwht(double*a,int n){ for(int L=1;L<n;L<<=1) for(int i=0;i<n;i+=L<<1) for(int j=i;j<i+L;j++){ double u=a[j],v=a[j+L]; a[j]=u+v; a[j+L]=u-v; } double s=1.0/sqrt((double)n); for(int i=0;i<n;i++) a[i]*=s; }
static inline void fwhtf(float*a,int n){ for(int L=1;L<n;L<<=1) for(int i=0;i<n;i+=L<<1) for(int j=i;j<i+L;j++){ float u=a[j],v=a[j+L]; a[j]=u+v; a[j+L]=u-v; } float s=1.0f/sqrtf((float)n); for(int i=0;i<n;i++) a[i]*=s; }
int NQ; long QOFF[4096]; int QBI[4096],QNBL[4096];
static inline void qlook(long Wo,int*bits,int*nb){ for(int i=0;i<NQ;i++) if(QOFF[i]==Wo){*bits=QBI[i];*nb=QNBL[i];return;} *bits=16;*nb=0; }
static long gWo; static const double* gx; static double* go; static int gO, gI, gbits, gnb;
static int gblkS, gnbr, gbpB, gsbSize;
static float xf[49152];
void jBf16(int t,int s,int e){
 for(int r=s;r<e;r++){ const u16* p=B+gWo/2+(long)r*gI;
  __m256 acc=_mm256_setzero_ps(); int k=0;
  for(;k+8<=gI;k+=8){
   __m128i v16=_mm_loadu_si128((const __m128i*)(p+k));
   __m256i v32=_mm256_cvtepu16_epi32(v16); v32=_mm256_slli_epi32(v32,16);
   __m256 vf=_mm256_castsi256_ps(v32), vx=_mm256_loadu_ps(xf+k);
   acc=_mm256_fmadd_ps(vf,vx,acc); }
  for(;k+4<=gI;k+=4){
   __m128i v16=_mm_loadl_epi64((const __m128i*)(p+k));
   __m128i v32=_mm_cvtepu16_epi32(v16); v32=_mm_slli_epi32(v32,16);
   __m128 vf=_mm_castsi128_ps(v32); __m128 vx=_mm_loadu_ps(xf+k);
   __m128 d=_mm_mul_ps(vf,vx); __m128 h=_mm_movehl_ps(d,d); d=_mm_add_ps(d,h);
   h=_mm_shuffle_ps(d,d,1); d=_mm_add_ps(d,h); __m128 ss=_mm256_castps256_ps128(acc);
   ss=_mm_add_ss(ss,d); acc=_mm256_insertf128_ps(acc,ss,0); }
  { float tp[8]; _mm256_storeu_ps(tp,acc); double a=(double)(tp[0]+tp[1]+tp[2]+tp[3]+tp[4]+tp[5]+tp[6]+tp[7]);
   for(;k<gI;k++){ u32 u=((u32)p[k])<<16; float f; memcpy(&f,&u,4); a+=(double)f*gx[k]; } go[r]=a; } } }
static float Hx[16384]; static float SH[1024]; static float SX[1024]; static signed char Q8[16384];
void jQ8(int t,int s,int e){
 for(int bj=s;bj<e;bj++){ float tp[64]; for(int j=0;j<gblkS;j++) tp[j]=(float)gx[bj*gblkS+j]; fwhtf(tp,gblkS);
  float st=0,amax=0; for(int j=0;j<gblkS;j++){ Hx[bj*gblkS+j]=tp[j]; st+=tp[j]; float aa=fabsf(tp[j]); if(aa>amax)amax=aa; }
  SH[bj]=st; float sxv=amax*0.0078740157f; SX[bj]=sxv; float ix=sxv>0.f?1.f/sxv:0.f;
  for(int j=0;j<gblkS;j++){ int q=(int)lrintf(tp[j]*ix); Q8[bj*gblkS+j]=(signed char)(q<-127?-127:(q>127?127:q)); } } }
void jMvQ(int t,int s,int e){
 for(int r=s;r<e;r++){ long bLo=(long)r*gI/gblkS; long long aFx=0;
  long b=bLo; int bj=0;
  while(bj<gnbr){ long sb=b/16; long sbOff=gWo+(long)sb*gsbSize; const unsigned char* p=Bb+sbOff;
   float ds=(float)rf32(sbOff), dm=(float)rf32(sbOff+4);
   const unsigned char* scP=p+8; const unsigned char* mnP=p+20; const unsigned char* wBase=p+32;
   int nblk=(bj+16<=gnbr)?16:(gnbr-bj);
   for(int local=0;local<nblk;local++,bj++,b++){ int bit6=local*6,sh6=bit6%8;
    u32 vs6=*(const u32*)(scP+bit6/8), vm6=*(const u32*)(mnP+bit6/8);
    float d=((float)((vs6>>sh6)&0x3F))/63.0f*ds;
    float m=-((float)((vm6>>sh6)&0x3F))/63.0f*dm;
    const unsigned char* wp=wBase+(long)local*gbpB;
   if(gbits==4){ const signed char* q8=Q8+bj*gblkS; int isum=0;
    if(gblkS>=32){
     __m256i sumi = _mm256_setzero_si256();
     for(int jb=0;jb<gblkS/2;jb+=16){
      __m128i v_wp128 = _mm_loadu_si128((const __m128i*)(wp+jb));
      __m256i v_wp = _mm256_cvtepu8_epi16(v_wp128);
      __m256i v_low = _mm256_and_si256(v_wp, _mm256_set1_epi16(0x000F));
      __m256i v_high = _mm256_and_si256(_mm256_srli_epi16(v_wp, 4), _mm256_set1_epi16(0x000F));
      __m256i v_packed = _mm256_or_si256(v_low, _mm256_slli_epi16(v_high, 8));
      __m256i v_q8 = _mm256_loadu_si256((const __m256i*)(q8 + 2*jb));
      __m256i dot1 = _mm256_maddubs_epi16(v_packed, v_q8);
      __m256i dot2 = _mm256_madd_epi16(dot1, _mm256_set1_epi16(1));
      sumi = _mm256_add_epi32(sumi, dot2);
     }
     int32_t tmp[8]; _mm256_storeu_si256((__m256i*)tmp, sumi);
     isum = tmp[0]+tmp[1]+tmp[2]+tmp[3]+tmp[4]+tmp[5]+tmp[6]+tmp[7];
    } else {
     for(int jb=0;jb<gblkS/2;jb++){ unsigned char by=wp[jb]; isum+=(int)(by&15)*(int)q8[2*jb]+(int)(by>>4)*(int)q8[2*jb+1]; }
    }
    aFx+=llrint((double)(d*SX[bj]*(float)isum+m*SH[bj])*16777216.0); }
   else { const float* hx=Hx+bj*gblkS; float cx=0.f;
    if(gbits==8){ for(int j=0;j<gblkS;j++) cx+=(float)wp[j]*hx[j]; }
    else if(gbits==6){ __m128 acc=_mm_setzero_ps();
     for(int j=0;j+4<=gblkS;j+=4){ long jb=(long)j*6; int sh=jb%8;
      u32 v=*(const u32*)(wp+jb/8);
      __m128i c=_mm_setr_epi32((int)((v>>sh)&0x3F),(int)((v>>(sh+6))&0x3F),(int)((v>>(sh+12))&0x3F),(int)((v>>(sh+18))&0x3F));
      acc=_mm_fmadd_ps(_mm_cvtepi32_ps(c),_mm_loadu_ps(hx+j),acc); }
     float tp[4]; _mm_storeu_ps(tp,acc); cx=tp[0]+tp[1]+tp[2]+tp[3];
     for(int j=(gblkS/4)*4;j<gblkS;j++){ long jb=(long)j*6; cx+=(float)((*(const u32*)(wp+jb/8)>>jb%8)&0x3F)*hx[j]; } }
    else { long wb=sbOff+32+(long)local*gbpB; for(int j=0;j<gblkS;j++) cx+=(float)codeN(wb,j,gbits)*hx[j]; }
    aFx+=llrint((double)(d*cx+m*SH[bj])*16777216.0); } }
  go[r]=(double)aFx/16777216.0; } } }
void mv(long Wo,const double*x,double*o,int O,int I){
 qlook(Wo,&gbits,&gnb); gWo=Wo; gx=x; go=o; gO=O; gI=I;
 if(gbits>=16){ for(int k=0;k<I;k++) xf[k]=(float)x[k]; pRun(O,jBf16); return; }
 long ne=(long)O*I; gblkS=(int)(ne/gnb); gnbr=I/gblkS; gbpB=gblkS*gbits/8; gsbSize=32+16*gbpB;
 pRun(gnbr,jQ8); pRun(O,jMvQ); }
void rn(const double*x,double*o,long Wo,int n){ double ss=0; for(int i=0;i<n;i++) ss+=x[i]*x[i]; double r=sqrt(ss/n+EPS); for(int i=0;i<n;i++) o[i]=x[i]/r*Wt(Wo,i); }
void rope(double*v,int nh,int pos){ int d2=HD/2; for(int hd=0;hd<nh;hd++) for(int i=0;i<d2;i++){ double ang=pos*exp(log(THETA)*(-2.0*i/HD)); double c=cos(ang),s=sin(ang); double a=v[hd*HD+i],b=v[hd*HD+i+d2]; v[hd*HD+i]=a*c-b*s; v[hd*HD+i+d2]=a*s+b*c; } }
void rnh(double*v,int nh,long Wo){ for(int hh=0;hh<nh;hh++){ double*s=v+hh*HD; double ss=0; for(int i=0;i<HD;i++) ss+=s[i]*s[i]; double r=sqrt(ss/HD+EPS); for(int i=0;i<HD;i++) s[i]=s[i]/r*Wt(Wo,i); } }
int amax(const double*v,int n){ int b=0; double m=v[0]; for(int i=1;i<n;i++) if(v[i]>m){m=v[i];b=i;} return b; }
double *KC,*VC; int maxT; double* g_xf;
void gatherRow(long base,int row,int n,double*out){ int bits,nb; qlook(base,&bits,&nb);
 if(bits>=16){ for(int i=0;i<n;i++) out[i]=Wt(base,(long)row*n+i); return; }
 long ne=(long)VOC*n; int blkS=(int)(ne/nb); int bpB=blkS*bits/8; int sbSize=32+16*bpB;
 long bLo=(long)row*n/blkS; int nbr=n/blkS;
 for(int bj=0;bj<nbr;bj++){ long b=bLo+bj; long sb=b/16; int loc=b%16;
  long sbOff=base+(long)sb*sbSize; const unsigned char* p=Bb+sbOff; double rec[64];
  double ds=rf32(sbOff), dm=rf32(sbOff+4); int bit6=loc*6,sh6=bit6%8;
  u32 vs=*(const u32*)(p+8+bit6/8), vm=*(const u32*)(p+20+bit6/8);
  double sc=((double)((vs>>sh6)&0x3F))/63.0*ds, mn=-((double)((vm>>sh6)&0x3F))/63.0*dm;
  long wOff=sbOff+32+(long)loc*bpB;
  for(int j=0;j<blkS;j++) rec[j]=sc*codeN(wOff,j,bits)+mn; fwht(rec,blkS);
  for(int j=0;j<blkS;j++) out[bj*blkS+j]=rec[j]; } }
void step(int tok,int pos,double* lg){
 static double *x,*h,*q,*k,*vv,*att,*ao,*h2,*g,*uu,*mm,*md,*xf;
 if(!x){ x=(double*)malloc(H*8);h=(double*)malloc(H*8);q=(double*)malloc(NH*HD*8);k=(double*)malloc(NKV*HD*8);vv=(double*)malloc(NKV*HD*8);att=(double*)malloc(NH*HD*8);ao=(double*)malloc(H*8);h2=(double*)malloc(H*8);g=(double*)malloc(DFF*8);uu=(double*)malloc(DFF*8);mm=(double*)malloc(DFF*8);md=(double*)malloc(H*8);xf=(double*)malloc(H*8); }
 gatherRow(EMB,tok,H,x);
 double scale=1.0/sqrt((double)HD); int group=NH/NKV;
 for(int l=0;l<L;l++){
  rn(x,h,LN1[l],H);
  mv(QW[l],h,q,NH*HD,H); if(QB[l]) for(int i=0;i<NH*HD;i++) q[i]+=Wt(QB[l],i);
  mv(KW[l],h,k,NKV*HD,H); if(KB[l]) for(int i=0;i<NKV*HD;i++) k[i]+=Wt(KB[l],i);
  mv(VW[l],h,vv,NKV*HD,H); if(VB[l]) for(int i=0;i<NKV*HD;i++) vv[i]+=Wt(VB[l],i);
  if(QN[l]) rnh(q,NH,QN[l]); if(KN[l]) rnh(k,NKV,KN[l]);
  rope(q,NH,pos); rope(k,NKV,pos);
  memcpy(KC+((long)l*maxT+pos)*NKV*HD,k,NKV*HD*8); memcpy(VC+((long)l*maxT+pos)*NKV*HD,vv,NKV*HD*8);
  for(int hh=0;hh<NH;hh++){ int kvh=hh/group; double sc[8192]; double mx=-1e300;
   for(int t=0;t<=pos;t++){ const double* kt=KC+((long)l*maxT+t)*NKV*HD+kvh*HD; double d=0; for(int j=0;j<HD;j++) d+=q[hh*HD+j]*kt[j]; d*=scale; sc[t]=d; if(d>mx)mx=d; }
   double den=0; for(int t=0;t<=pos;t++){ sc[t]=exp(sc[t]-mx); den+=sc[t]; }
   for(int j=0;j<HD;j++){ double a=0; for(int t=0;t<=pos;t++){ const double* vt=VC+((long)l*maxT+t)*NKV*HD+kvh*HD; a+=sc[t]/den*vt[j]; } att[hh*HD+j]=a; } }
  mv(OW[l],att,ao,H,NH*HD); for(int i=0;i<H;i++) x[i]+=ao[i];
  rn(x,h2,LN2[l],H);
  mv(GW[l],h2,g,DFF,H); mv(UW[l],h2,uu,DFF,H);
  for(int i=0;i<DFF;i++) mm[i]=g[i]/(1.0+exp(-g[i]))*uu[i];
  mv(DW[l],mm,md,H,DFF); for(int i=0;i<H;i++) x[i]+=md[i];
 }
 rn(x,xf,NORMW,H); g_xf=xf; mv(LMHEAD,xf,lg,VOC,H);
}
static size_t _blobSz=0; static double* _lg=NULL;
void song_init(const char* layout_path,const char* blob_path,int n_threads){
 int nth=n_threads>0?n_threads:1; char* on=getenv("SONG_THREADS"); if(on) nth=atoi(on); pInit(nth);
 FILE* lf=fopen(layout_path,"r");
 fscanf(lf,"%d %d %d %d %d %d %d %lf %lf",&H,&L,&NH,&NKV,&HD,&DFF,&VOC,&THETA,&EPS);
 fscanf(lf,"%ld %ld %ld",&EMB,&NORMW,&LMHEAD);
 for(int l=0;l<L;l++) fscanf(lf,"%ld %ld %ld %ld %ld %ld %ld %ld %ld %ld %ld %ld %ld %ld",&LN1[l],&LN2[l],&QW[l],&QB[l],&KW[l],&KB[l],&VW[l],&VB[l],&OW[l],&GW[l],&UW[l],&DW[l],&QN[l],&KN[l]);
 fscanf(lf,"%*s %d",&NQ); for(int i=0;i<NQ;i++) fscanf(lf,"%ld %d %d",&QOFF[i],&QBI[i],&QNBL[i]);
 fclose(lf);
 int fd=open(blob_path,O_RDONLY); struct stat st; fstat(fd,&st);
 _blobSz=(size_t)st.st_size;
 B=(const u16*)mmap(NULL,st.st_size,PROT_READ,MAP_PRIVATE,fd,0); Bb=(const unsigned char*)B; close(fd);
 maxT=8192;
 KC=malloc((long)L*maxT*NKV*HD*8); VC=malloc((long)L*maxT*NKV*HD*8);
 _lg=malloc((long)VOC*8); }
int song_prime(const int* token_ids,int n){ for(int p=0;p<n;p++) step(token_ids[p],p,_lg); return amax(_lg,VOC); }
int song_decode_one(int tok,int pos,int vocab_size,double* logits_out){
 step(tok,pos,_lg);
 if(logits_out) memcpy(logits_out,_lg,(long)VOC*8);
 return amax(_lg,VOC); }
void song_free(void){
 if(B){ munmap((void*)B,_blobSz); B=NULL; Bb=NULL; }
 free(KC); KC=NULL; free(VC); VC=NULL; free(_lg); _lg=NULL; }

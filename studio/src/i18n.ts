// 7-language Studio dictionary (zh-Hans, zh-Hant, en, ja, ko, ru, es).
export type Locale = "zh-Hans" | "zh-Hant" | "en" | "ja" | "ko" | "ru" | "es";
export type Language = Locale | "zh";
export const LOCALES: readonly Locale[] = ["zh-Hans", "zh-Hant", "en", "ja", "ko", "ru", "es"];
export const LOCALE_NAMES: Record<Locale, string> = {
  "zh-Hans": "简体中文", "zh-Hant": "繁體中文", en: "English",
  ja: "日本語", ko: "한국어", ru: "Русский", es: "Español",
};
export function normalizeLanguage(raw?: string | null, fb: Locale = "zh-Hans"): Locale {
  const n = (raw ?? "").trim().toLowerCase().replace(/_/g, "-");
  if (/^zh-(?:hant|tw|hk|mo)/.test(n)) return "zh-Hant";
  if (/^zh/.test(n)) return "zh-Hans";
  for (const [re, c] of [[/^en/, "en"], [/^(?:ja|jp)/, "ja"], [/^(?:ko|kr)/, "ko"], [/^ru/, "ru"], [/^es/, "es"]] as const) {
    if (re.test(n)) return c;
  }
  return fb;
}
const M2 = "!#%'*+02", M3 = "4789:;<>@[]^~", P = `brand|DMRun Studio
overview|生态总览|O4'K
operator|服主台|O4';
develo!N|开发者!mD4']
ateli!k绘图师工坊|A4'J
online|已连接|Connected%@mo|演示预'effl#, d!Z
c4*ting|#X中|C4'^
o4+||!k断|Disc42Uba!Br42s模式 · 更改仅保留在本次会话#H。46)!zChanges stay in thi!Kession.
close|关闭|Cl!?
lock|解锁|Unl!B
u4&1ed|令牌|Token
to!6|访问!WAcc%F 4(14,STitle+~到4gm4JD#;4(340dHint|输入4(S 启动时!I出的44@0MEnter+[e a46G pri!qd when4.v22r!b.
#Vme|切换明暗主题|Switch t!b2,anguage!}语言4)n4(e4*BButton|中文 / EN|EN!<!J
nav|工作区导航|Workspace !bigation
hero|空间站控制#N心|St4(c control
deck|管理服务器实例、调试 DM 运行2b，创%a#a像素与地图2n7:3e your fleet, debug4RA#aruntime, and build s47[art4(smaps.*dalth|4Vu就绪4&fready
%IningCo%c|*R*u|R4(2 in%fnces
players|在线人数|P4': 7M:
newServer|新建2,%4New s4(A41,4+kI4'+#D4+Z4*Fw4a<s4d?台4d%*2tem*;t!q快速导入|Quick import
4W9|%W舰队|Active4ZR
ent*p进#T%T7wIn 4657|UDesc4la4l/同步仓库与回合部署|Manage4Q_, Git sync4c9rou!6deploym'Es8,U43*热重载%Y性能剖析%Y BYOND 差异测试|Hot r#;ad, profil4eX%c4+[comparisons86B42u编辑 DMI 动画7/6色7,O检查|Ed*m!b%+im7%9s%oalettes7&U
nova|N!3Sec2v / TG7-~模板|4'=!q4+p
splurt4*C4,n4zS
custom|自定义4WzHub 4^x|C4(c4'~reposi%ly
emptyF4rs从%^创建你的第一个4ih7Q6Cre7Q.irst4j5 fr%Ua 7'n.
name|#l名称|I4+Ln!^
r'T_url|4=o URL|G4=D !h
br#yh|分支|B4&c
dme_path|DME 入口4&1ent#Ypoint
http_7;j|HTTP 端#04&B7?)c4GI|2+4I;
ca+.l|取消|C4&c
saved9,p保存|Sav9,0one|操作完成|Co2Det!bcopy|复制|C!<
!Kie#d4'li#)72b90b加载中…|L4':!=
no%O暂无记录|No2jcords
select7k-目标7k'Target7k_remove|删除|Del*D'tnfirm4'J!n#i {4eH}？4+*7YN4);?4.4|确认|C4&t2y%u2r配置4O9 4+)gur73I'zfresh|刷新|R4&t+oarch|搜索|S4&c
cl!<|清空|Cl!?
enabl4U(启用|E4'*
dis4(e9KGD4';
miss4Y8未检测到|Unavaila!t
det9d@#Y!t|D4'K
pen4c{待处理|P4'*8[~8['中8Zv
stoppe%.停止|S4'*
9@09zs9Kh#E!e!K4,Ui!h#I!h4';
crashe%4崩溃|C4')+rerge!^合并|M4&s4c)lict|有冲突|C4';47l'K47*46Q|平滑*aGraceful s!^
re4,B立即重#N|R4': now
8Jt|8Sh结束8T/D4'I at8PCend
prewarm|预热缓7F>P4': cache
rollback%{%5滚|R!N b!Q
g7qj打开游戏8ldg!Q
git|8d0与定时更新4&c& s%Cdul4T0eng:SX引擎#*#o7.qE4'Y &7/e!Nsol8(O%>9j>台#H指标|C4'|#Gmetrics
policy|8(>8}&策略|R8'-8z24*B
i90@val|*l拉取周期|Pu0E4(f
minu9>r每 {n} 分钟|Every4'9!w
hour4*4小%24*7h
manu%x手4oFM!B%U4bA_end4g9|R4e-immediate4_?|I4'<4oKMode|4oF;'6|D9>E m!e7eYP4HQ7fa4Mz7g)4L{s!H%u2C#(|S!H7%Iwebhook8YnW4'Z
secret|4'[ 密钥4&w4)Z
reve2/显示 / 隐藏|Show!Bhide7GJs|PR 9T>7H/!<test 4)*
pr|!Z编号|!6number!^;3Z标题（可选）|4'9 (op4}(al)
addPr8QF入439Add43O4KYResult|最近2GRecen9w:::Atree_dir::a树目8YVW4(C !^ec9DAnetw!h|网络与8{WN4'J &8|Qs
bind_*Gr|绑定地址|B!Q a!Qes!zyo!}na:A(9.B9|t原生%N4&u4*242c4-Ktopic4-@To!W #c4'b4-lpublic9Ok公开9NQP4(19LQ;/K8CG参:uxR4': 4]t:Fbfines|宏9uG(-D)|D4'| !K4c{|添加4br
auto_8/n8AV自动80/A!b 4(S
#/h_m7?X身份验证|A!Qe'bc7p4mmunity|社区信息|C4']
:3|_9y);3W9y7;6B9xs4*Dd:U8#&介绍|D!Eri4GI4*C+.g!N|地'%|Reg4)?tags|#p标签444t!Z
hub4[)Hub4Y84'k4a;key4))公钥4&1p4a|!h
admin_<@A;2?员<U8d!Z<U+extra_env|环境变量|Environ7oYvari9:@s4+[ar++额外4n_（每行:T_7MVEx!h !hu;7Y (one p+r;iX)
k*|键|K*Jvalue|值|Va!<
fi%o|8Y&文件|C8Wr 4)I4*Q|!zF!<
visual%H%&表单|%R / v419raw|原始#<本|Raw t+I8~@>[HDiff|><N>;V|P4'| c>8R
8{zup|备份已写<yx{:_0}|B4(Q writte4Vb4)K4-+>(A覆盖#^有*r时将73x:].%*>'7xis9Yj4Dd are92Qed %R0h8M(.
all|全部|All
paus:Q7停滚%5|Pa!E sc9>r%=9Ozume|恢复!zRe!H4*8tickMs|T!9 耗*B4&B7Xb
pha%i阶段|Ph!?
up7a+#6间|Up!H>]bgs9;7日志|L7vPl!Q
stream|!a来源|Log 4'l
<k9|<n/R<lswai:,A等待数据|A4'K data
hot%r<57<27
4&28t?!n|R4'98tRatch4yW监听4y{ 4'ker
4&Bd_7*t#%#1|W4(B4c|43[_c>*A%q次*W44Ss
fail#|4*{失败#/F!q%4r4,3last4+nms|上#0+:Las4EMtotal_procs4+}ed|累计过程|To!t 4)Y4+masset4,)资源4+}4)l
7;;|变更0w@Q94Io4210a新编译的'20k<fri+l46eerrors|#%诊@gzagnosti!n<qY:4c<xb器4xs4.1 4)[r
sa;rb[-V始采样:ht capture
analyze:{i并分%&:|1 & 4(e
t:mj|下载 Chrome Tr!T JSON|Down4wkC4)v48d7-X正在'j4I)r;@cidle@>>闲|Idl<;(lls|::b次调用4&Ac!Z4o(b91}516>BO29验室4'qdiff #5
c8v@DM 代码|!6c!N8&Pset|示<1&P4&c
arithmetic|算术|A4'M
list|列表|L!<s%U+Ls|坐:oH4Ck>zb
>Q|e|对比7ah9AX>U/
m7AJ|[,.一致|Ma!K;w(4(s!b有02|D+fere<Gjtoo2yIDE 工具链4&At!Zchain
vsc0B<c7 VS C!E 8Xp<e94'o0n7i8s4xeOnly[ha:ex支持内#H!7>D/The o[g[ru[n@ sup:(s@rr@o{t-in ex40cs.
dmi|>sj@~O>wx4&cpixels &>w>
g9BbGAGS 灰度>~>4&c>zT%7m#sM @(.速]5F!?>|b<jPp>tR8bbs|7Vp7ROAs0T7R2@kzDmi@k' 'w>g]!E
st@ek状态[G)4,R4&c#O增!d:c)4+94,BName#P名4-)>i;>[9路径|P!<
wid!N宽04|Wid!Qheight|高!SH4&c
dirs|方向|D:f0:=lfram*J帧83i!B*Jzoom|缩放|Z!<
grid|4[V网格|P4Zb g!T
on#||洋葱皮|On@AYkin<t@cil|铅笔 (B)|P4'I !E
eraser|橡#T (E)|E4'I !E9V@l|填充 (G)|Floo80sl !Q
dropp#m吸色 (I#mye4(3 !Q
mi81H|水平镜+8 (M)|M4'k X !K
col!z颜#w|Co!?
undo|撤销|U!<
redo8A&做|Re!K7'-|7+h^1'A4'] 9i}[oI|播放[nQ<|AP!?9P?9O|%[wind|往返#4%i!H^?8#24c&延迟 (ds)4d2 4(c !W:|Q4(Q:}G#94}I4l1
#24)*移除!jR@,c4)Z4q|%h<Lb43+!B<<QDmi<;y .dmi<<14&c
push!k并热推4(d& hot-p!h4)kSent>Oh#,请求#1至@5;@Z2[l2equested4.w to4+}
r#2om|随机配4f.R4')7]E]KK图层追踪|La!H 8jc
4*e|7g&[O6P4,v[{(|Z #N!04')!Zg<r0区域%28QVArea 4'|
tile%q块详情|T!B7lymapS@IZ查找预制体7Wx@JS4w8fab 7rc
hits|匹+s>.1项8q{8Q*[wzA9N1|没有#+的9QyNo4)|ing9S+4;Y:aI点击8+6或@]N结果'_看*i8D.S[&c[_ri+(or!Bs4;Zr<XQ.7yIu8&v!B:}]:|q:|T
edi0q7ja画布7jecanvas
duplic8/(;tp已存在|N7'jal:O) ex9&Ai#Jlid~&q无效|I4': input9kZ|4}h:56|R4zR ::t
blank8?J默认+?<C8a+{8@1]zcn]6d2o;(aV+X*&l^3M<.P];V]A<@M>fr]E=
signout[8.除;xN[8R;xR[)<4.2:qi>s(40f+Xu+F~]C需要~]f7C9ir!wrsc_rev|4&C
8Br4'{4&T
client4(Q4&x
top:ZR9k8:H.!6:XUp>7Ks|>5V9{yN4'99|SINFO|<g'I!<
WARN|警告|W!<
ERROR|错误|4&Q
turf<]_块|T!<
area7M'7Lc
mob|%|物|Mob
obj|!@体|Object
p[KzalPus;:r7s7，7rp4t> · {4vs};=l]QY,7r54xS4+p
===
over79I^s,|^fg|^X3|~>d!qmo|connec;^k9mm|close|4kX|un4lutheme|~~Puage|~{8~vA~]3~LF~Aq~9|]wm]IY]E<>Tt[gY>W<2>|;o};1]:gj8S(9z0!?m
概要|運営|開発|アトリエ|接続済|デモ!9]*>切;=F閉じる|解]l>!oークン|テ!1マ|言語|ナビ|制御セ!Oタ!L|準備完了9np規サ!@バ!G作業場|フ%/!:#E|キャ!u!{ル|^6?[b?起動|]&/再!9ホッ'/ロ!~ド!G読込|プ!=#Eァイラ:|u比較:=9編集:7Z8Yx:4A'U#W#9
개요|운영|!4발|아틀리에|연결됨|데모!9 중|!3끊김|닫기|잠금 해제|토큰|테마|언어|탐색|!L!4 센터|준비#R새 서버|작업 공간|인스턴!(|취소|저장!g로고침|시!i|%A지|재!9핫 '+!U드|다!@ !6프!.파일러4@3%2교4@1편집4@2팔레트4@A맵
Обзор|Операт!?Раз!>ботка|Ателье|В сети|Демо|Подкл…#Uт!5.|Закрыть!N4&BТокен!5#C#~Язык|Навигация|Ц!mтр упр!Yл!D!WГо'aво#1!2ый'8*4ве4;)д'pы|Фл!|%rм#F%KСох#i#_'3+bн#R!?!]тарт!5%3п#cес4'8+-%-езагруз054,E!gрофил!v4S[т#S4Sz4SI!?M
>Htn|O7Xbdor@VPar>K8o|Taller|Co7V@!}!zmo4'[9Uz@_Q4*5Cerra40Qbloque!H|Tema|Idio!9Navegación|%=t'E est4'{;{Yo|Nuevo s7u8d*dEsp#&os:b0ta~TS%xGuard!<Actualiz!EIniciar^l1n0-Rei4(2!Bcarga4&C!WPerfil4OYLab 4Wk4V|态总览台开发绘图师连线预断~*>锁权换语区导间务实舰队^Zp>ch载异验画阶调储设[{V@jN>&q错[,N颜镜帧宽项无确删复选择|態總覽臺開發繪圖師連線預斷關閉鎖權換語區導間務實艦隊啟動時熱載異驗畫階調儲設網絡參數編譯診錯標簽顏鏡幀寬項無確刪復選擇`;
const d88 = (i: number) => { const c = P.charCodeAt(i); return c - 37 - (c > 92 ? 1 : 0) - (c > 96 ? 1 : 0); };
let D = "";
for (let i = 0; i < P.length;) {
  let m = M2.indexOf(P[i]), c: number, s: number;
  if (m >= 0) { c = m * 88 + d88(i + 1); s = D.length - (((c / 3) | 0) + 1); D += D.slice(s, s + (c % 3) + 1); i += 2; }
  else if ((m = M3.indexOf(P[i])) >= 0) { c = (m * 88 + d88(i + 1)) * 88 + d88(i + 2); s = D.length - (((c / 16) | 0) + 1); D += D.slice(s, s + (c % 16) + 1); i += 3; }
  else D += P[i++];
}
const [baseRaw, extraRaw] = D.split("\n===\n");
const [ks, jaR, koR, ruR, esR, stR] = extraRaw.split("\n");
const [S, T] = stR.split("|");
const zh: Record<string, string> = Object.create(null);
const en: Record<string, string> = Object.create(null);
const zhHant: Record<string, string> = Object.create(null);
for (const line of baseRaw.split("\n")) {
  const [k, z, e = z] = line.split("|");
  zh[k] = z; en[k] = e;
  let v = "";
  for (const ch of z) { const x = S.indexOf(ch); v += x < 0 ? ch : T[x]; }
  zhHant[k] = v;
}
const ov = (b: Record<string, string>, r: string) => {
  const d: Record<string, string> = Object.assign(Object.create(null), b);
  const keys = ks.split("|"), vals = r.split("|");
  for (let i = 0; i < keys.length; i++) if (vals[i]) d[keys[i]] = vals[i];
  return d;
};
export const DICT: Record<Language, Record<string, string>> = {
  zh, "zh-Hans": zh, "zh-Hant": zhHant, en,
  ja: ov(en, jaR), ko: ov(en, koR), ru: ov(en, ruR), es: ov(en, esR),
};
export let language: Locale = "zh-Hans";
export function setLanguage(value: Language) { language = normalizeLanguage(value); }
export function t(key: string, params: Record<string, string | number> = {}) {
  return (DICT[language][key] ?? DICT.en[key] ?? key).replace(
    /\{(\w+)\}/g,
    (match, name: string) => String(params[name] ?? match),
  );
}

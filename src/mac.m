#import <AppKit/AppKit.h>
#import <Security/Security.h>
#import <CoreServices/CoreServices.h>
#import <WebKit/WebKit.h>
#import <UserNotifications/UserNotifications.h>
#import <Quartz/Quartz.h>
#import <PDFKit/PDFKit.h>
#import <libxml/HTMLparser.h>
#import <os/signpost.h>

static NSString *str(const char *c) {
    return c ? [NSString stringWithUTF8String:c] ?: @"" : @"";
}
static char *copyString(NSString *s) {
    return s ? strdup(s.UTF8String) : NULL;
}
static char *jsonString(id object) {
    NSData *data = [NSJSONSerialization dataWithJSONObject:object options:0 error:nil];
    return data ? copyString([[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding]) : NULL;
}

// One callback queue per request. The Rust receiver and byte slice stay alive
// until completion, including the last delegate callback on a cancelled task.
typedef bool (*Receiver)(void *, const uint8_t *, size_t, int);
@interface MGTransport : NSObject<NSURLSessionDataDelegate>
@property(nonatomic) Receiver receive;
@property(nonatomic) void *context;
@property(nonatomic) int status;
@property(nonatomic,copy) NSString *location;
@property(nonatomic,strong) dispatch_semaphore_t done;
@property(nonatomic,strong) NSError *error;
@end
@implementation MGTransport
-(void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
 willPerformHTTPRedirection:(NSHTTPURLResponse *)response newRequest:(NSURLRequest *)request
 completionHandler:(void (^)(NSURLRequest *))handler {
    _status = (int)response.statusCode;
    _location = request.URL.absoluteString ?: response.allHeaderFields[@"Location"];
    handler(nil);
}
-(void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)task
 didReceiveResponse:(NSURLResponse *)response completionHandler:(void (^)(NSURLSessionResponseDisposition))handler {
    _status = (int)((NSHTTPURLResponse*)response).statusCode;
    handler(NSURLSessionResponseAllow);
}
-(void)URLSession:(NSURLSession *)session dataTask:(NSURLSessionDataTask *)task didReceiveData:(NSData *)data {
    if (data.length && !_receive(_context,data.bytes,data.length,_status)) [task cancel];
}
-(void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task didCompleteWithError:(NSError *)error {
    _error = error;
    dispatch_semaphore_signal(_done);
}
@end
int mg_http(const char *method,const char *url,const char *token,const char *type,
            const uint8_t *payload,size_t length,Receiver receive,void *ctx, bool local) {
    @autoreleasepool {
        NSURL *target = [NSURL URLWithString:str(url)];
        if (!target) return -1;
        NSMutableURLRequest *r = [NSMutableURLRequest requestWithURL:target];
        r.HTTPMethod = str(method);
        if (length) r.HTTPBody = [NSData dataWithBytes:payload length:length];
        if (token && token[0]) [r setValue:[@"Bearer " stringByAppendingString:str(token)] forHTTPHeaderField:@"Authorization"];
        if (type && type[0]) [r setValue:str(type) forHTTPHeaderField:@"Content-Type"];
        NSURLSessionConfiguration *cfg=NSURLSessionConfiguration.ephemeralSessionConfiguration;
        cfg.HTTPShouldSetCookies=NO;
        cfg.HTTPShouldUsePipelining=NO;
        cfg.URLCache=nil;
        cfg.HTTPCookieStorage=nil;
        cfg.URLCredentialStorage=nil;
        cfg.requestCachePolicy=NSURLRequestReloadIgnoringLocalCacheData;
        cfg.timeoutIntervalForRequest=local ? 90.0 : 35.0;
        cfg.timeoutIntervalForResource=local ? 300.0 : 120.0;
        if (local) cfg.connectionProxyDictionary=@{@"HTTPEnable":@NO,@"HTTPSEnable":@NO,@"SOCKSEnable":@NO,@"ProxyAutoConfigEnable":@NO};
        MGTransport *delegate = [MGTransport new];
        delegate.receive=receive;delegate.context=ctx;delegate.done=dispatch_semaphore_create(0);
        NSURLSession *session=[NSURLSession sessionWithConfiguration:cfg delegate:delegate delegateQueue:nil];
        [[session dataTaskWithRequest:r] resume];
        dispatch_semaphore_wait(delegate.done, DISPATCH_TIME_FOREVER);
        [session finishTasksAndInvalidate];
        return delegate.error ? -(int)labs(delegate.error.code) : delegate.status;
    }
}
int mg_fetch(const char *url,const char *token,const char *accept,const char *agent,
             Receiver receive,void *ctx,char **location,bool local) {
    @autoreleasepool {
        NSURL *target = [NSURL URLWithString:str(url)];
        if (!target) return -1;
        NSMutableURLRequest *r = [NSMutableURLRequest requestWithURL:target];
        r.HTTPMethod = @"GET";
        if (token && token[0]) [r setValue:[@"Bearer " stringByAppendingString:str(token)] forHTTPHeaderField:@"Authorization"];
        if (accept && accept[0]) [r setValue:str(accept) forHTTPHeaderField:@"Accept"];
        if (agent && agent[0]) [r setValue:str(agent) forHTTPHeaderField:@"User-Agent"];
        if ([target.host.lowercaseString isEqualToString:@"api.github.com"])
            [r setValue:@"2022-11-28" forHTTPHeaderField:@"X-GitHub-Api-Version"];
        NSURLSessionConfiguration *cfg=NSURLSessionConfiguration.ephemeralSessionConfiguration;
        cfg.HTTPShouldSetCookies=NO;
        cfg.HTTPShouldUsePipelining=NO;
        cfg.URLCache=nil;
        cfg.HTTPCookieStorage=nil;
        cfg.URLCredentialStorage=nil;
        cfg.requestCachePolicy=NSURLRequestReloadIgnoringLocalCacheData;
        cfg.timeoutIntervalForRequest=30.0;
        cfg.timeoutIntervalForResource=180.0;
        if (local) cfg.connectionProxyDictionary=@{@"HTTPEnable":@NO,@"HTTPSEnable":@NO,@"SOCKSEnable":@NO,@"ProxyAutoConfigEnable":@NO};
        MGTransport *delegate = [MGTransport new];
        delegate.receive=receive;delegate.context=ctx;delegate.done=dispatch_semaphore_create(0);
        NSURLSession *session=[NSURLSession sessionWithConfiguration:cfg delegate:delegate delegateQueue:nil];
        [[session dataTaskWithRequest:r] resume];
        dispatch_semaphore_wait(delegate.done, DISPATCH_TIME_FOREVER);
        [session finishTasksAndInvalidate];
        if (location && delegate.location.length) *location = copyString(delegate.location);
        return delegate.error ? -(int)labs(delegate.error.code) : delegate.status;
    }
}
int mg_secret(const char *account,const char *value,char **result,int op) {
    @autoreleasepool {
        NSMutableDictionary *q=[@{(__bridge id)kSecClass:(__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService:@"app.mailgull.mac",
            (__bridge id)kSecAttrAccount:str(account),
            (__bridge id)kSecAttrSynchronizable:@NO} mutableCopy];
        if(op==2) return (int)SecItemDelete((__bridge CFDictionaryRef)q);
        if(op==1){
            NSData *bytes=[str(value) dataUsingEncoding:NSUTF8StringEncoding];
            NSDictionary *changes=@{(__bridge id)kSecValueData:bytes};
            OSStatus code=SecItemUpdate((__bridge CFDictionaryRef)q,(__bridge CFDictionaryRef)changes);
            if(code!=errSecItemNotFound) return (int)code;
            q[(__bridge id)kSecValueData]=bytes;
            q[(__bridge id)kSecAttrAccessible]=(__bridge id)kSecAttrAccessibleWhenUnlockedThisDeviceOnly;
            return (int)SecItemAdd((__bridge CFDictionaryRef)q,NULL);
        }
        q[(__bridge id)kSecReturnData]=@YES;
        q[(__bridge id)kSecMatchLimit]=(__bridge id)kSecMatchLimitOne;
        CFTypeRef item=NULL;
        OSStatus code=SecItemCopyMatching((__bridge CFDictionaryRef)q,&item);
        if(code==errSecSuccess && item){
            NSData *bytes=CFBridgingRelease(item);
            *result=copyString([[NSString alloc] initWithData:bytes encoding:NSUTF8StringEncoding]);
        }
        return (int)code;
    }
}
// Do not run a nested AppKit event loop inside the GPUI mouse handler.
// Each panel owns its completion until it returns a selection or cancellation.
typedef void (*PanelDone)(void *, char *);
void mg_pick(const char *title,bool single,void *ctx,PanelDone done) {
    @autoreleasepool {
        NSOpenPanel *p=[NSOpenPanel openPanel];
        if(!p){done(ctx,NULL);return;}
        p.title=str(title);p.allowsMultipleSelection=!single;p.canChooseDirectories=NO;
        [p beginWithCompletionHandler:^(NSModalResponse result){
            done(ctx,result==NSModalResponseOK ? jsonString([p.URLs valueForKey:@"path"]) : NULL);
        }];
    }
}
void mg_save(const char *file,void *ctx,PanelDone done){
    @autoreleasepool {
        NSSavePanel *p=[NSSavePanel savePanel];
        if(!p){done(ctx,NULL);return;}
        p.nameFieldStringValue=str(file);
        [p beginWithCompletionHandler:^(NSModalResponse result){
            done(ctx,result==NSModalResponseOK ? copyString(p.URL.path) : NULL);
        }];
    }
}
bool mg_open_url(const char *url){
    @autoreleasepool {
        NSURL *target=[NSURL URLWithString:str(url)];
        return target && [NSWorkspace.sharedWorkspace openURL:target];
    }
}
void mg_badge(int count){
    @autoreleasepool {
        NSApp.dockTile.badgeLabel=count>0?[NSString stringWithFormat:@"%d",count]:nil;
    }
}
void mg_notify(const char *title,const char *body,const char *identifier,double wait){
    @autoreleasepool {
        if(!NSBundle.mainBundle.bundleIdentifier) return;
        UNUserNotificationCenter *center=UNUserNotificationCenter.currentNotificationCenter;
        UNMutableNotificationContent *content=[UNMutableNotificationContent new];
        content.title=str(title);content.body=str(body);
        NSString *key=str(identifier);
        [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert|UNAuthorizationOptionSound
          completionHandler:^(BOOL granted, NSError *err){
            (void)err; if(!granted)return;
            UNNotificationTrigger *when=wait>0 ? [UNTimeIntervalNotificationTrigger triggerWithTimeInterval:MAX(1,wait) repeats:NO] : nil;
            [center addNotificationRequest:[UNNotificationRequest requestWithIdentifier:key content:content trigger:when]
                    withCompletionHandler:nil];
        }];
    }
}
void mg_cancel_notification(const char *identifier) {
    @autoreleasepool {
        if(NSBundle.mainBundle.bundleIdentifier)
            [UNUserNotificationCenter.currentNotificationCenter removePendingNotificationRequestsWithIdentifiers:@[str(identifier)]];
    }
}
static void nodes(xmlNodePtr node, NSMutableArray *out, int level) {
    if(level>48)return;
    for(;node && out.count<32000;node=node->next){
        if(node->type==XML_TEXT_NODE||node->type==XML_CDATA_SECTION_NODE){
            if(node->content)[out addObject:@{@"text":str((const char *)node->content)}];
            continue;
        }
        if(node->type!=XML_ELEMENT_NODE)continue;
        NSString *tag=str((const char*)node->name).lowercaseString;
        NSMutableDictionary *attrs=[NSMutableDictionary dictionary];
        for(xmlAttrPtr a=node->properties;a && attrs.count<40;a=a->next){
            xmlChar *v=xmlGetProp(node,a->name);
            if(v){attrs[str((const char*)a->name).lowercaseString]=str((const char*)v);xmlFree(v);}
        }
        [out addObject:@{@"tag":tag,@"attrs":attrs}];
        nodes(node->children,out,level+1);
        [out addObject:@{@"tag":tag,@"end":@YES}];
    }
}
char *mg_document(const uint8_t *html,size_t length) {
    @autoreleasepool {
        if(length==0||length>8*1024*1024)return NULL;
        htmlDocPtr doc=htmlReadMemory((const char*)html,(int)length,NULL,"UTF-8",
              HTML_PARSE_NONET|HTML_PARSE_NOERROR|HTML_PARSE_NOWARNING|HTML_PARSE_NODEFDTD|HTML_PARSE_COMPACT);
        if(!doc)return NULL;
        NSMutableArray *out=[NSMutableArray array];
        nodes(xmlDocGetRootElement(doc),out,0);
        xmlFreeDoc(doc);
        return jsonString(out);
    }
}
@interface MGPreview : NSObject<WKNavigationDelegate,NSWindowDelegate,QLPreviewPanelDataSource>
@property(nonatomic,strong) NSMutableArray<NSWindow*> *panels;
@property(nonatomic,strong) NSURL *file;
@end
@implementation MGPreview
-(void)windowWillClose:(NSNotification*)notification {[_panels removeObject:notification.object];}
-(void)webView:(WKWebView*)view decidePolicyForNavigationAction:(WKNavigationAction*)action decisionHandler:(void (^)(WKNavigationActionPolicy))decide {
    NSURL *url=action.request.URL;
    if([url.absoluteString isEqualToString:@"about:blank"]&&action.navigationType==WKNavigationTypeOther){decide(WKNavigationActionPolicyAllow);return;}
    decide(WKNavigationActionPolicyCancel);
    if(action.navigationType==WKNavigationTypeLinkActivated && [url.scheme.lowercaseString isEqualToString:@"https"]){
        NSAlert *alert=[NSAlert new];alert.messageText=@"在浏览器中打开外部链接？";
        alert.informativeText=url.absoluteString;
        [alert addButtonWithTitle:@"取消"];[alert addButtonWithTitle:@"打开"];
        if([alert runModal]==NSAlertSecondButtonReturn)[NSWorkspace.sharedWorkspace openURL:url];
    }
}
-(NSInteger)numberOfPreviewItemsInPreviewPanel:(QLPreviewPanel*)panel{return _file?1:0;}
-(id<QLPreviewItem>)previewPanel:(QLPreviewPanel*)panel previewItemAtIndex:(NSInteger)index{return _file;}
@end
static MGPreview *previewController(void) {
    static MGPreview *owner=nil;
    if(!owner){owner=[MGPreview new];owner.panels=[NSMutableArray array];}
    return owner;
}
void mg_html(const char *title,const char *safeHTML) {
    @autoreleasepool {
        WKWebViewConfiguration *config=[WKWebViewConfiguration new];
        config.websiteDataStore=WKWebsiteDataStore.nonPersistentDataStore;
        config.defaultWebpagePreferences.allowsContentJavaScript=NO;
        config.preferences.javaScriptCanOpenWindowsAutomatically=NO;
        WKWebView *web=[[WKWebView alloc] initWithFrame:NSMakeRect(0,0,790,710) configuration:config];
        web.navigationDelegate=previewController();
        NSWindow *panel=[[NSWindow alloc] initWithContentRect:web.frame
            styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskResizable|NSWindowStyleMaskMiniaturizable
            backing:NSBackingStoreBuffered defer:NO];
        panel.title=str(title);
        panel.contentView=web;
        panel.delegate=previewController();
        panel.releasedWhenClosed=NO;
        [previewController().panels addObject:panel];
        [web loadHTMLString:str(safeHTML) baseURL:nil];
        [panel center];[panel makeKeyAndOrderFront:nil];
    }
}
bool mg_quarantine(const char *path){
    @autoreleasepool {
        NSURL *file=[NSURL fileURLWithPath:str(path)];
        NSDictionary *details=@{
            (__bridge NSString*)kLSQuarantineAgentNameKey:@"MailGull",
            (__bridge NSString*)kLSQuarantineTimeStampKey:[NSDate date],
            (__bridge NSString*)kLSQuarantineTypeKey:(__bridge NSString*)kLSQuarantineTypeEmailAttachment
        };
        return [file setResourceValue:details forKey:NSURLQuarantinePropertiesKey error:nil];
    }
}
void mg_preview(const char *path){
    @autoreleasepool {
        MGPreview *owner=previewController();
        owner.file=[NSURL fileURLWithPath:str(path)];
        QLPreviewPanel *panel=QLPreviewPanel.sharedPreviewPanel;
        panel.dataSource=owner;[panel reloadData];[panel makeKeyAndOrderFront:nil];
    }
}
char *mg_pdf(const uint8_t *data,size_t n){
    @autoreleasepool {
        if(!n||n>12582912)return NULL;
        PDFDocument *pdf=[[PDFDocument alloc] initWithData:[NSData dataWithBytes:data length:n]];
        NSMutableString *text=[NSMutableString string];
        for(NSUInteger i=0;i<MIN(60,pdf.pageCount) && text.length<150000;i++){
            [text appendString:[pdf pageAtIndex:i].string ?: @""];
            [text appendString:@"\n"];
        }
        return copyString(text);
    }
}
void mg_trace(uint64_t number,bool start) {
    static os_log_t log;
    static dispatch_once_t once;
    dispatch_once(&once,^{log=os_log_create("app.mailgull.mac", OS_LOG_CATEGORY_POINTS_OF_INTEREST);});
    if(start)os_signpost_interval_begin(log,number,"MailSearch");
    else os_signpost_interval_end(log,number,"MailSearch");
}

#import <sqlite3.h>

// Use the same FTS5 tokenizer and position stream for both directions of
// AROUND. No need to load, decode and tokenize the entire matched MIME body.
static void orderedNear(const Fts5ExtensionApi *api,Fts5Context *fts,
                        sqlite3_context *result,int count,sqlite3_value **values) {
    if(count!=1 || api->xPhraseCount(fts)!=2) {
        sqlite3_result_int(result,0);return;
    }
    Fts5PhraseIter left,right;
    int lc,lo,rc,ro;
    int err=api->xPhraseFirst(fts,0,&left,&lc,&lo);
    if(err==SQLITE_OK)err=api->xPhraseFirst(fts,1,&right,&rc,&ro);
    if(err!=SQLITE_OK){sqlite3_result_error_code(result,err);return;}
    int distance=sqlite3_value_int(values[0]);
    int width=api->xPhraseSize(fts,0);
    while(lc>=0 && rc>=0) {
        if(rc<lc || (rc==lc && ro-lo<width)){
            api->xPhraseNext(fts,&right,&rc,&ro);
        }else if(rc==lc && ro-lo-width<=distance){
            sqlite3_result_int(result,1);return;
        }else{
            api->xPhraseNext(fts,&left,&lc,&lo);
        }
    }
    sqlite3_result_int(result,0);
}

int mg_fts(sqlite3 *db) {
    fts5_api *api=NULL;
    sqlite3_stmt *stmt=NULL;
    int rc=sqlite3_prepare_v2(db,"SELECT fts5(?1)",-1,&stmt,NULL);
    if(rc!=SQLITE_OK)return rc;
    rc=sqlite3_bind_pointer(stmt,1,&api,"fts5_api_ptr",NULL);
    if(rc==SQLITE_OK && sqlite3_step(stmt)!=SQLITE_ROW)rc=SQLITE_ERROR;
    sqlite3_finalize(stmt);
    if(rc!=SQLITE_OK || !api)return SQLITE_ERROR;
    return api->xCreateFunction(api,"mailgull_ordered",NULL,orderedNear,NULL);
}

// Resolve time zones against the operating system's tzdata, including DST.
int64_t mg_ical_time(const char *value,const char *zone){
    @autoreleasepool {
        NSTimeZone *tz = str(zone).length ? [NSTimeZone timeZoneWithName:str(zone)] : NSTimeZone.localTimeZone;
        if (!tz) return INT64_MIN;
        NSDateFormatter *fmt=[NSDateFormatter new];
        fmt.locale=[NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"];
        fmt.timeZone=tz;
        fmt.dateFormat=@"yyyyMMdd'T'HHmmss";
        NSDate *date=[fmt dateFromString:str(value)];
        return date ? (int64_t)date.timeIntervalSince1970 : INT64_MIN;
    }
}

void mg_startup_error(const char *message){
    @autoreleasepool{
        [NSApplication sharedApplication];
        NSAlert *alert=[NSAlert new];
        alert.messageText=@"MailGull 无法启动";
        alert.informativeText=str(message);
        [alert addButtonWithTitle:@"关闭"];
        [alert runModal];
    }
}

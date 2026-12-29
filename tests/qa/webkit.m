// Link the same Objective-C implementation used by the application. Only
// replace the enclosing NSWindow in this standalone test, never show it.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#import <Quartz/Quartz.h>
#import <PDFKit/PDFKit.h>
@interface MGHiddenWindow : NSWindow
@end
@implementation MGHiddenWindow
-(void)makeKeyAndOrderFront:(id)sender {}
@end
#define NSWindow MGHiddenWindow
#import "../../src/mac.m"
#undef NSWindow

// Exercise the embedded reader as well as the separate HTML preview. A theme
// or details change must replace the old card without duplicating the thread.
static BOOL checkThread(void) {
    void *ptr=mg_thread_create(NULL,NULL,NULL,NULL);
    MGThreadWebView *view=(__bridge MGThreadWebView *)ptr;
    view.frame=NSMakeRect(0,0,420,560);
    mg_thread_layout(ptr,.125,18,.25,23);
    assert(view.layer.masksToBounds && view.layer.maskedCorners == kCALayerMaxXMaxYCorner);
    assert(view.layer.cornerRadius == 23);
    mg_thread_layout(ptr,.125,18,.25,0);
    assert(view.layer.cornerRadius == 0);
    mg_thread_layout(ptr,.125,18,.25,23);
    assert(view.layer.cornerRadius == 23);
    NSDate *end=[NSDate dateWithTimeIntervalSinceNow:5];
    while(!view.shellReady && end.timeIntervalSinceNow>0) {
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.02]];
    }
    if(!view.shellReady) { mg_thread_destroy(ptr); return NO; }
    const int64_t ids[]={1,2};
    NSDictionary *first=@{@"id":@1,@"ver":@1,@"open":@NO,@"fromName":@"林知夏",@"multi":@YES};
    for(int version=1;version<=2;version++) {
        NSDictionary *last=@{@"id":@2,@"ver":@(version),@"open":@YES,@"multi":@YES,
            @"fromName":@"陈思远",@"plainHtml":@"复核设计稿",@"time":@"10:20",
            @"hasHtml":@YES,@"forcePlain":@YES,@"canUnsub":@YES,
            @"details":version==1?@[]:@[@[@"发件人",@"sender@example.test"]],
            @"files":@[@{@"slot":@0,@"name":@"交互说明.pdf",@"size":@"123 KB"}],@"totalFiles":@1};
        char *json=jsonString(@{@"tid":@7,@"dark":@(version==2),@"split":@YES,@"narrow":@YES,
                               @"messages":@[first,last]});
        mg_thread_update(ptr,json,"",ids,2);
        free(json);
    }
    __block BOOL checked=NO, valid=NO;
    NSString *check=@"document.querySelectorAll('.mg-card').length===2"
        " && document.querySelector('.mg-card:last-of-type').dataset.mid==='2'"
        " && document.querySelectorAll('.mg-footer').length===1"
        " && [...document.querySelectorAll('.mg-footer .mg-pill')].every(el=>"
        "    getComputedStyle(el).paddingLeft==='9px' && getComputedStyle(el).paddingRight==='9px')"
        " && document.documentElement.dataset.theme==='dark'"
        " && document.querySelector('.mg-details').textContent.includes('sender@example.test')"
        " && document.querySelector('.mg-plain').textContent==='复核设计稿'"
        " && document.documentElement.scrollWidth<=innerWidth"
        " && document.querySelector('.mg-card').getBoundingClientRect().x===18.125"
        " && document.querySelector('.mg-card').getBoundingClientRect().y===.25"
        " && (()=>{const btn=document.querySelector('.mg-more'),menu=document.querySelector('.mg-menu');"
        "    btn.click();const ok=menu.matches(':popover-open') && menu.getBoundingClientRect().right<=innerWidth"
        "    && ['copy-body','read-html','toggle-plain','unsubscribe','reply-all-msg','forward-msg']"
        "       .every(a=>menu.querySelector('[data-act='+a+']')?.dataset.id==='2');"
        "    menu.querySelector('[data-act=copy-body]').click();return ok && !menu.matches(':popover-open');})()"
        " && ['file-save','file-preview','ask-summary','ask-translate','suggest-reply','reply','reply-all','forward']"
        "      .every(act=>document.querySelectorAll('[data-act='+act+']').length===1)";
    [view evaluateJavaScript:check inFrame:nil inContentWorld:WKContentWorld.defaultClientWorld
          completionHandler:^(id result,NSError *error) {
        valid=error==nil && [result isEqual:@YES];
        checked=YES;
    }];
    while(!checked && end.timeIntervalSinceNow>0) {
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.02]];
    }
    mg_thread_destroy(ptr);
    return valid;
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
        NSData *input=NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
        NSString *html=[[NSString alloc] initWithData:input encoding:NSUTF8StringEncoding];
        if(!html.length)return 2;
        mg_html("MailGull WK test",html.UTF8String);
        NSWindow *panel=previewController().panels.lastObject;
        WKWebView *view=(WKWebView*)panel.contentView;
        if(!view || panel.visible || !view.navigationDelegate ||
           view.configuration.websiteDataStore.isPersistent ||
           view.configuration.defaultWebpagePreferences.allowsContentJavaScript ||
           view.configuration.preferences.javaScriptCanOpenWindowsAutomatically)return 3;
        NSDate *end=[NSDate dateWithTimeIntervalSinceNow:18];
        __block BOOL checked=NO, valid=NO;
        while(end.timeIntervalSinceNow>0 && (view.loading || !view.URL)) {
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.02]];
        }
        if(![view.URL.absoluteString isEqualToString:@"about:blank"] || view.loading)return 4;
        // A host-side assertion in an isolated content world. No script or
        // handler from the email is allowed to run in the page world.
        NSString *check=@"document.body.textContent.includes('费用已报销')"
            " && document.body.querySelector('strong')?.textContent === 'MG-8071'"
            " && document.body.textContent.includes('外部图片')"
            " && !document.querySelector('script,svg,form,iframe,[onclick],[onload],link')"
            " && document.images.length === 1 && document.images[0].naturalWidth === 1"
            " && document.images[0].src.startsWith('data:image/gif;')"
            " && document.links.length === 1 && document.links[0].protocol === 'https:'"
            " && document.querySelector('meta[http-equiv]')?.content.includes(\"default-src 'none'\")";
        [view evaluateJavaScript:check inFrame:nil inContentWorld:WKContentWorld.defaultClientWorld
              completionHandler:^(id result,NSError *error) {
            checked=YES;
            valid=error==nil && [result isEqual:@YES];
            if(error)fprintf(stderr,"WK error %ld\n",(long)error.code);
        }];
        while(!checked && end.timeIntervalSinceNow>0) {
            [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.02]];
        }
        if(!valid)return 5;
        [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:.35]];
        if(![view.URL.absoluteString isEqualToString:@"about:blank"] || panel.visible)return 6;
        [panel close];
        return checkThread()?0:7;
    }
}

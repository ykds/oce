# OCE 交互设计说明

## 如何判断侧栏为什么闪

| 现象 | 术语 | 在 OCE 中如何区分 |
|---|---|---|
| 刷新按钮整体上下移动 | 布局偏移 | 原连接行从 74 点收缩到 54 点，导致下方工具栏上移 20 点。 |
| 搜索框和表名短暂消失 | 加载状态切换 | 原侧栏遇到连接中状态就只画加载图标并提前返回。 |
| 位置和内容不变，只有底色变化 | 悬停反馈 | 指针离开按钮后底色恢复，和请求是否完成无关。 |

前两种现象都能从 src/workspace.rs 和 src/main.rs 原有逻辑解释。优先修复前两项，保留第三项，方便定位当前操作。回归测试会暂缓第二次目录响应，比较等待期间与刷新前的搜索框和目录截图。

## 按影响排序的设计术语

| 术语与实例 | 在这里的含义 | 可以直接提出的验收要求 |
|---|---|---|
| 1. [危险操作确认框 · IBM Carbon](https://carbondesignsystem.com/components/modal/usage/) | 确认不可逆操作时，标题和操作按钮都要说清后果。 | 将「确认卸载」改为「清除配置并卸载」，明确本机范围。 |
| 2. [布局偏移 · web.dev](https://web.dev/articles/cls) | 已显示的元素因其他内容改变尺寸而移位。 | 等待目录响应时，库名和刷新按钮坐标保持不变。 |
| 3. [保留上一次数据 · TanStack Query](https://tanstack.com/query/latest/docs/framework/react/guides/paginated-queries) | 请求完成前继续显示上一份可用结果。 | 同库刷新时保留目录，跨库时禁止把旧表当成新库的表。 |
| 4. [最小破坏性操作 · WAI APG](https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/) | 对无法撤销的选择，初始焦点应优先给安全操作。 | 弹窗刚出现时按回车应取消卸载。 |
| 5. [警示对话框 · WAI APG](https://www.w3.org/WAI/ARIA/apg/patterns/alertdialog/) | 需要用户暂停并回应的重要消息，应该简短且具体。 | 标出受影响的连接数量和未保存查询，允许按 Esc 退出。 |
| 6. [颜色使用 · WCAG 1.4.1](https://www.w3.org/WAI/WCAG22/Understanding/use-of-color.html) | 重要含义需要颜色以外的视觉线索。 | 即使去掉红色，也能从警示图形和「永久删除」读懂风险。 |
| 7. [可访问名称 · WAI APG](https://www.w3.org/WAI/ARIA/apg/patterns/button/) | 图标按钮需要一个可以被读出的动作名。 | 太阳和月亮按钮的名称与提示都描述点击后将切换到的主题。 |
| 8. [配色偏好 · MDN](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/At-rules/@media/prefers-color-scheme) | 系统设置可以表达用户对深浅色的偏好。 | 首次启动沿用系统偏好，之后记住用户的手动选择。 |

## 可借用的经验与边界

- **网页性能**。借用布局偏移的诊断方法，在同一窗口尺寸下比较元素位置。原生 egui 没有浏览器的 CLS 统计窗口，因此直接比较指定区域的像素。
- **异步数据访问**。借用保留上一次数据的做法。数据库切换涉及查询目标，只有连接和库名一致时才可沿用旧目录。
- **辅助技术**。借用安全初始焦点、可访问名称和非颜色提示。原生控件用 egui 的焦点和控件信息接口，读屏效果仍需在 VoiceOver 中单独验证。

## 重写后的需求

卸载前明确区分移入废纸篓的应用、永久清除的本机配置与密码、可能丢失的查询和保留的数据库内容。取消获得初始焦点。刷新目录时保持工具栏位置、搜索词、Schema 展开状态与可见结果，允许取消加载。在侧栏底部的设置面板中切换主题或打开卸载确认框。外观偏好跨启动保存，卸载时一并移除。

还应关注卸载时仍在运行的查询。关闭客户端不能保证服务器停止执行，因此有运行中任务时弹窗需额外说明。

## 从深色切换到浅色时的亮度与快捷键录入

「刺眼」有三个可区分的来源。如果只在点击的一瞬间明显，先看过渡时长。如果几秒后仍觉得白，看大面积底色的相对亮度。如果需要眯眼辨字，看文字与底色的对比度。原有工作台直接切换主题，查询面板为纯白。先解决前两项，第三项用来检查浅色调整的副作用。

| 按影响排序的术语与实例 | 对 OCE 的意义 | 可直接提出的要求 |
|---|---|---|
| [相对亮度 · W3C](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) | 描述颜色从黑到白的亮度位置，关系到长时间看查询面板的感受。 | 将纯白面板改成浅灰，画布再暗一层。 |
| [过渡时长 · MDN](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Properties/transition) | 决定深色切到浅色需要多久。 | 主工作台在 320 毫秒内提亮。 |
| [缓动函数 · MDN](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Properties/transition) | 决定过渡过程中每一刻的变化速度。 | 起点和终点放慢，中间平稳提亮。 |
| [对比度 · WCAG](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) | 文字与底色的相对亮度比影响辨读。 | 调暗底色后同步加深浅色模式辅助文字，普通文字以 4.5∶1 为检查目标。 |
| [快捷键录入器 · KeyboardShortcuts](https://github.com/sindresorhus/KeyboardShortcuts) | 用实际按键替代手工拼写组合。 | 点击符号框后接收一次组合，Esc 取消，提供恢复默认。 |
| [修饰键 · Apple](https://support.apple.com/en-us/102650) | 改变主键作用的按键在 Mac 菜单里有约定符号。 | 每个按键用一个圆角方块，按 ⌃⌥⇧⌘ 的顺序显示选中的符号，主键放在最右侧。 |
| [全局快捷键 · KeyboardShortcuts](https://github.com/sindresorhus/KeyboardShortcuts) | 即使其他应用处于前台，也可以唤起快捷查询。 | 检查系统占用，注册和保存成功再替换旧组合。 |
| [非文本对比度 · WCAG](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html) | 图标也需要与相邻背景形成清晰的明暗差。 | 对照两种主题检查按键符号与恢复箭头，关键图形以 3∶1 为检查目标。 |
| [减少动态效果 · MDN](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/At-rules/@media/prefers-reduced-motion) | 用户可能希望跳过非必要的动画。 | 尊重 macOS 的减少动态效果偏好，保留柔和底色。 |

网页动效提供了时长与缓动函数的设计方法，egui 只在过渡期间额外请求重绘，原生标题栏由系统绘制。无障碍设计提供了文字和图标的对比度指标，这些指标不能预测实际屏幕亮度或个人舒适度。Mac 菜单提供修饰键符号，应用内菜单也无法列出其他程序的全部局部绑定。

### 重写后的需求

主工作台从深色切至浅色时平滑提亮，以灰白层次区分画布、侧栏和 SQL 面板。外观滑块左侧为太阳，右侧为月亮，支持点击与拖动。点击快捷查询的任一独立键帽都能录入完整组合，允许取消、恢复默认和跨启动保存。注册冲突或写入失败时保留可用的旧组合。卸载清理快捷键偏好和临时文件。

## 字体和层次

界面使用 Noto Sans SC Regular，SQL 编辑器保留 Menlo 等宽字体，中文由 Noto Sans SC 补齐。使用内嵌字体，无需在用户系统中安装。字体来自 [Google Fonts 的 Noto Sans SC](https://github.com/google/fonts/tree/main/ofl/notosanssc)，用 fontTools 将可变字体实例化为 400 字重，许可随应用放在 Contents/Resources/NotoSansSC-OFL.txt。

设置面板和提示气泡使用居中的柔和投影，模糊半径为 22 点。连接弹窗使用 30 点，工作台面板使用 14 点，键帽使用 4 点。弱化常态边框，选中和键盘焦点仍使用强调色。

## MCP 客户端的说明层级

截图中四句说明与勾选项几乎同等醒目，属于视觉层级不清。AGY 的特例和通用选项挤在一起，属于分组不当。每次操作都要扫过低频信息，说明需要按需披露。优先解决最后一项，因为增加行距仍会让所有用户阅读同一组说明。

| 按影响排序的术语与实例 | 对应问题 | 可以直接提出的验收要求 |
|---|---|---|
| 1. [按需披露 Details · GOV.UK](https://design-system.service.gov.uk/components/details/) | 把少数用户需要的背景放在可主动打开的说明里。 | 注册范围常显，AGY 特例和移除规则可点开查看。 |
| 2. [视觉层级 Visual hierarchy · NN/g](https://www.nngroup.com/articles/principles-visual-design/) | 让主任务、风险、补充说明按重要性进入视线。 | 先看客户端，再看保护选项，最后确认更改。 |
| 3. [提示文字 Hint text · GOV.UK](https://design-system.service.gov.uk/components/checkboxes/) | 短句解释紧邻选项的直接后果。 | 保护开启时显示目录范围和终端限制，关闭时说明已有规则保留。 |
| 4. [复选框 Checkbox · GOV.UK](https://design-system.service.gov.uk/components/checkboxes/) | 勾选表示待提交的选择。 | 点击保护卡只改变本次选择，点击应用后写入。 |
| 5. [邻近性 Proximity · NN/g](https://www.nngroup.com/articles/principles-visual-design/) | 距离告诉用户哪些信息属于同一个操作。 | 保护提示与标题紧邻，底部操作独立留白。 |
| 6. [对比 Contrast · NN/g](https://www.nngroup.com/articles/principles-visual-design/) | 通过明暗与色彩区分待处理项和静态说明。 | 待更改数量使用强调色，辅助信息在两种主题下均可读。 |
| 7. [工具提示 Tooltip · IBM Carbon](https://carbondesignsystem.com/components/tooltip/usage/) | 悬停提供上下文补充信息。 | 配置路径可悬停查看，关键后果始终可见。 |
| 8. [事务型对话框 Transactional modal · IBM Carbon](https://carbondesignsystem.com/components/modal/usage/) | 将一组选择交给用户统一确认或取消。 | 更改数靠左，取消与应用靠右，应用为唯一主按钮。 |

公共服务表单借助提示文字和按需披露让长表单容易扫描。桌面弹窗空间固定，说明适合浮层，展开时应保持按钮原位。企业管理控制台常用事务型对话框批量确认；OCE 的客户端各自写入，可能部分成功，因此仍需逐行标明失败。尤其要区分规则已写入和沙箱已实测生效。

### 重写后的需求

在 MCP 客户端弹窗中按选择、保护、确认分组。把自动共享范围和凭据保护范围放在相关操作附近，低频说明按需查看。切换保护状态时保持布局稳定，分别呈现注册状态和目录规则状态，保留现有权限与注册行为。

## 结果行内编辑

双击进入行内编辑，单击保留复制行为。取消旧的详情弹窗，避免一次手势对应两种动作。焦点离开后恢复原有排版，草稿用行底色、左侧标记或文档描边提示。MongoDB 文档保留字段名、层级与类型，悬停显示增删入口。刷新和确认集中在结果工具栏。刷新提示明确会放弃本页草稿，写入确认提示目标和数量，两者可取消。只读结果双击说明原因。工作台在库名旁显示可识别的表名。可删除的 SQL 行通过右键菜单标记，MongoDB 文档通过卡片上的按钮标记。待删除行显示「待删」，文档显示「撤销删除」。确认框分别列出更新和删除数量，明确提示永久删除。

import { createRouter, createWebHistory, type RouteRecordRaw } from 'vue-router'
import HomeView from '@/features/home/HomeView.vue'

export const routes: RouteRecordRaw[] = [
  { path: '/', name: 'home', component: HomeView },
  { path: '/tools', name: 'tools', component: () => import('@/features/home/AllToolsView.vue') },
  { path: '/tools/:id', name: 'tool', component: () => import('@/features/tools/ToolView.vue') },
  { path: '/viewer', name: 'viewer', component: () => import('@/features/viewer/ViewerView.vue') },
  { path: '/jobs', name: 'jobs', component: () => import('@/features/jobs/JobsView.vue') },
  { path: '/history', name: 'history', component: () => import('@/features/history/HistoryView.vue') },
  { path: '/settings', name: 'settings', component: () => import('@/features/settings/SettingsView.vue') },
  { path: '/engines', name: 'engines', component: () => import('@/features/engines/EnginesView.vue') },
  { path: '/about', name: 'about', component: () => import('@/features/about/AboutView.vue') },
  { path: '/:pathMatch(.*)*', redirect: '/' },
]

export function makeRouter() {
  return createRouter({ history: createWebHistory(), routes })
}
